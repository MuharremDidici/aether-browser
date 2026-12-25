//! X25519 + scrypt + AES-256-GCM pairing mailbox protocol for Sync v2 relays.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::rngs::OsRng;
use rand::RngCore;
use scrypt::{scrypt, Params as ScryptParams};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use super::super::crypto::{
    constant_time_eq, derive_sync_subkeys, hkdf_sha256_expand, hkdf_sha256_extract,
    validate_sync_kdf_meta,
};
#[cfg(test)]
use super::super::delta_v2::validate_pairing_code;
use super::super::delta_v2::CROCKFORD_BASE32_ALPHABET;
use super::super::{SYNC_KEY_LEN, SYNC_NONCE_LEN, SYNC_SCRYPT_LOG_N, SYNC_SCRYPT_P, SYNC_SCRYPT_R};
use super::{
    decode_pairing_bundle_root_key, validate_relay_segment, PairingKeyBundle,
    MAX_RELAY_PAIR_MSG_BYTES, PAIRING_BUNDLE_VERSION, PAIRING_SECRET_CHARS,
};

type HmacSha256 = Hmac<Sha256>;

#[cfg(test)]
const PAIRING_ENVELOPE_VERSION: u32 = 1;

#[cfg(test)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SealedPairingEnvelope {
    v: u32,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[cfg(test)]
fn derive_pairing_room_key(
    normalized_code: &str,
    room_id: &str,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let salt = Sha256::digest(format!("aether-sync:v2:pair-room-salt:{room_id}").as_bytes());
    let params = ScryptParams::new(
        SYNC_SCRYPT_LOG_N,
        SYNC_SCRYPT_R,
        SYNC_SCRYPT_P,
        SYNC_KEY_LEN,
    )
    .map_err(|e| format!("Invalid pairing scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    scrypt(normalized_code.as_bytes(), &salt, &params, &mut *key)
        .map_err(|e| format!("Pairing key derivation failed: {e}"))?;
    Ok(key)
}

#[cfg(test)]
fn pairing_room_aad(room_id: &str, normalized_code: &str) -> Vec<u8> {
    format!("aether-sync:v2:pair-room-aad:{room_id}:{normalized_code}").into_bytes()
}

/// Encrypts a [`PairingKeyBundle`] for opaque transit through `/v2/pair/{room_id}/msg`.
#[cfg(test)]
pub fn seal_pairing_bundle(
    bundle: &PairingKeyBundle,
    pairing_code: &str,
    room_id: &str,
) -> Result<String, String> {
    let normalized_code = validate_pairing_code(pairing_code)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let root_bytes = Zeroizing::new(
        B64.decode(bundle.root_key_b64.trim())
            .map_err(|e| format!("Invalid root_key_b64: {e}"))?,
    );
    if root_bytes.len() != SYNC_KEY_LEN {
        return Err("Pairing bundle root key must be 32 bytes".to_string());
    }
    let mut rk = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    rk.copy_from_slice(&root_bytes);
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Pairing bundle namespaceId does not match derived root key".to_string());
    }

    let mut normalized = bundle.clone();
    normalized.version = PAIRING_BUNDLE_VERSION;
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize pairing bundle: {e}"))?,
    );

    let room_key = derive_pairing_room_key(&normalized_code, &room)?;
    let cipher = Aes256Gcm::new_from_slice(&*room_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let aad = pairing_room_aad(&room, &normalized_code);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| format!("Pairing bundle encryption failed: {e}"))?;

    let env = SealedPairingEnvelope {
        v: PAIRING_ENVELOPE_VERSION,
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    };
    let env_json = serde_json::to_vec(&env)
        .map_err(|e| format!("Failed to serialize pairing envelope: {e}"))?;
    Ok(B64.encode(env_json))
}

/// Decrypts and validates an opaque pairing mailbox payload into a [`PairingKeyBundle`].
#[cfg(test)]
pub fn open_pairing_bundle(
    payload_b64: &str,
    pairing_code: &str,
    room_id: &str,
) -> Result<PairingKeyBundle, String> {
    let normalized_code = validate_pairing_code(pairing_code)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid pairing payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("Pairing payload exceeds maximum allowed size".to_string());
    }
    let env: SealedPairingEnvelope = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid pairing envelope JSON: {e}"))?;
    if env.v != PAIRING_ENVELOPE_VERSION {
        return Err(format!("Unsupported pairing envelope version: {}", env.v));
    }
    let nonce_bytes = B64
        .decode(env.nonce_b64.trim())
        .map_err(|e| format!("Invalid pairing nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid pairing nonce length".to_string());
    }
    let ciphertext = B64
        .decode(env.ciphertext_b64.trim())
        .map_err(|e| format!("Invalid pairing ciphertext base64: {e}"))?;

    let room_key = derive_pairing_room_key(&normalized_code, &room)?;
    let cipher = Aes256Gcm::new_from_slice(&*room_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let aad = pairing_room_aad(&room, &normalized_code);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                "Pairing bundle decryption failed (wrong code or tampered payload)".to_string()
            })?,
    );

    let bundle: PairingKeyBundle = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted pairing bundle JSON: {e}"))?;
    if bundle.version != PAIRING_BUNDLE_VERSION {
        return Err(format!(
            "Unsupported pairing bundle version: {}",
            bundle.version
        ));
    }
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let root_bytes = Zeroizing::new(
        B64.decode(bundle.root_key_b64.trim())
            .map_err(|e| format!("Invalid decrypted root_key_b64: {e}"))?,
    );
    if root_bytes.len() != SYNC_KEY_LEN {
        return Err("Decrypted pairing bundle root key must be 32 bytes".to_string());
    }
    let mut rk = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    rk.copy_from_slice(&root_bytes);
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Decrypted pairing bundle namespaceId mismatch".to_string());
    }
    Ok(bundle)
}

/// Generates a client-only 80-bit CSPRNG pairing secret formatted as 16 Crockford Base32 chars.
/// Never transmitted to the relay server.
pub fn generate_pairing_secret() -> Zeroizing<String> {
    let mut rnd = Zeroizing::new([0u8; PAIRING_SECRET_CHARS]);
    OsRng.fill_bytes(&mut *rnd);
    let mut out = Zeroizing::new(String::with_capacity(PAIRING_SECRET_CHARS));
    for b in rnd.iter() {
        out.push(CROCKFORD_BASE32_ALPHABET[(*b & 0x1F) as usize] as char);
    }
    out
}

/// Validates and canonicalizes a 16-character (80-bit) Crockford Base32 pairing secret.
pub fn validate_pairing_secret(raw: &str) -> Result<Zeroizing<String>, String> {
    let mut cleaned = Zeroizing::new(
        raw.chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| c.to_ascii_uppercase())
            .collect::<String>(),
    );
    if cleaned.len() != PAIRING_SECRET_CHARS {
        return Err(
            "Pairing secret must be exactly 16 Crockford Base32 characters (80-bit entropy)"
                .to_string(),
        );
    }
    for b in cleaned.as_bytes() {
        if !CROCKFORD_BASE32_ALPHABET.contains(b) {
            return Err("Invalid Crockford Base32 character in pairing secret".to_string());
        }
    }
    let out = Zeroizing::new(std::mem::take(&mut *cleaned));
    Ok(out)
}

/// Ephemeral X25519 keypair bytes (`secret` zeroized on drop).
pub struct X25519KeypairBytes {
    pub secret: Zeroizing<[u8; 32]>,
    pub public: [u8; 32],
}

impl X25519KeypairBytes {
    pub fn generate() -> Self {
        let mut sk_bytes = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(&mut *sk_bytes);
        let sk = StaticSecret::from(*sk_bytes);
        let pk = PublicKey::from(&sk);
        Self {
            secret: sk_bytes,
            public: pk.to_bytes(),
        }
    }
}

/// Derives `scrypt(pairing_secret, "aether-pair-auth:" || room_id)` for PAKE-like binding.
pub fn derive_pairing_auth_key(
    pairing_secret: &str,
    room_id: &str,
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let normalized = validate_pairing_secret(pairing_secret)?;
    let room = validate_relay_segment(room_id, "room_id")?;
    let mut salt = Vec::with_capacity(17 + room.len());
    salt.extend_from_slice(b"aether-pair-auth:");
    salt.extend_from_slice(room.as_bytes());
    let params = ScryptParams::new(
        SYNC_SCRYPT_LOG_N,
        SYNC_SCRYPT_R,
        SYNC_SCRYPT_P,
        SYNC_KEY_LEN,
    )
    .map_err(|e| format!("Invalid pairing scrypt parameters: {e}"))?;
    let mut key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    scrypt(normalized.as_bytes(), &salt, &params, &mut *key)
        .map_err(|e| format!("Pairing auth key derivation failed: {e}"))?;
    Ok(key)
}

fn compute_joiner_pk_mac(scrypt_key: &[u8; SYNC_KEY_LEN], pk_b: &[u8; 32]) -> [u8; 32] {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(scrypt_key).expect("HMAC-SHA256 accepts 32-byte key");
    mac.update(b"joiner-pk:");
    mac.update(pk_b);
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

fn derive_x25519_wrap_key(
    shared_secret: &[u8; 32],
    scrypt_key: &[u8; SYNC_KEY_LEN],
    room_id: &str,
    pk_a: &[u8; 32],
    pk_b: &[u8; 32],
) -> Result<Zeroizing<[u8; SYNC_KEY_LEN]>, String> {
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(shared_secret);
    ikm[32..].copy_from_slice(scrypt_key);

    let mut salt_hasher = Sha256::new();
    salt_hasher.update(b"aether-sync:v2:x25519-salt:");
    salt_hasher.update(room_id.as_bytes());
    let salt: [u8; 32] = salt_hasher.finalize().into();

    let prk = hkdf_sha256_extract(&salt, &*ikm);
    let mut info = Vec::with_capacity(31 + 32 + 32);
    info.extend_from_slice(b"aether-sync:v2:pair-bundle-wrap");
    info.extend_from_slice(pk_a);
    info.extend_from_slice(pk_b);

    let mut wrap_key = Zeroizing::new([0u8; SYNC_KEY_LEN]);
    hkdf_sha256_expand(&prk, &info, &mut *wrap_key)?;
    Ok(wrap_key)
}

fn x25519_bundle_aad(room_id: &str, pk_a: &[u8; 32], pk_b: &[u8; 32]) -> Vec<u8> {
    let mut aad = Vec::with_capacity(room_id.len() + 64);
    aad.extend_from_slice(room_id.as_bytes());
    aad.extend_from_slice(pk_a);
    aad.extend_from_slice(pk_b);
    aad
}

fn decode_32_b64(raw: &str, label: &str) -> Result<[u8; 32], String> {
    let bytes = B64
        .decode(raw.trim())
        .map_err(|e| format!("Invalid {label} base64: {e}"))?;
    if bytes.len() != 32 {
        return Err(format!("Invalid {label} length: expected 32 bytes"));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Wire payload posted by Device B (`role: "joiner_hello"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JoinerHelloMessage {
    pub role: String,
    pub pk_b: String,
    pub mac_b: String,
}

/// Wire payload posted by Device A (`role: "initiator_bundle"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitiatorBundleMessage {
    pub role: String,
    pub pk_a: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// Device B step 1: generates ephemeral X25519 keypair and builds authenticated `joiner_hello`.
pub fn build_joiner_hello(
    pairing_secret: &str,
    room_id: &str,
) -> Result<(X25519KeypairBytes, String), String> {
    let scrypt_key = derive_pairing_auth_key(pairing_secret, room_id)?;
    let kp_b = X25519KeypairBytes::generate();
    let mac_b = compute_joiner_pk_mac(&scrypt_key, &kp_b.public);
    let msg = JoinerHelloMessage {
        role: "joiner_hello".to_string(),
        pk_b: B64.encode(kp_b.public),
        mac_b: B64.encode(mac_b),
    };
    let json =
        serde_json::to_vec(&msg).map_err(|e| format!("Failed to serialize joiner_hello: {e}"))?;
    Ok((kp_b, B64.encode(json)))
}

/// Device A step 2a: parses and verifies Device B's `macB` in constant time.
pub fn verify_joiner_hello(
    payload_b64: &str,
    pairing_secret: &str,
    room_id: &str,
) -> Result<[u8; 32], String> {
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid joiner_hello payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("joiner_hello exceeds maximum allowed size".to_string());
    }
    let msg: JoinerHelloMessage = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid joiner_hello JSON: {e}"))?;
    if msg.role != "joiner_hello" {
        return Err("Unexpected pairing message role (expected joiner_hello)".to_string());
    }
    let pk_b = decode_32_b64(&msg.pk_b, "pkB")?;
    let mac_b = decode_32_b64(&msg.mac_b, "macB")?;
    let scrypt_key = derive_pairing_auth_key(pairing_secret, room_id)?;
    let expected_mac = compute_joiner_pk_mac(&scrypt_key, &pk_b);
    if !constant_time_eq(&mac_b, &expected_mac) {
        return Err("joiner_hello MAC verification failed".to_string());
    }
    Ok(pk_b)
}

/// Device A step 2b: verifies `joiner_hello`, performs X25519 DH, derives `wrap_key`,
/// and seals `PairingKeyBundle` with AES-256-GCM + AAD = `room_id || pkA || pkB`.
pub fn complete_initiator_bundle(
    bundle: &PairingKeyBundle,
    sk_a_bytes: &[u8; 32],
    joiner_hello_b64: &str,
    pairing_secret: &str,
    room_id: &str,
) -> Result<String, String> {
    let room = validate_relay_segment(room_id, "room_id")?;
    let salt = validate_sync_kdf_meta(&bundle.kdf)?;
    let rk = decode_pairing_bundle_root_key(bundle)?;
    let subkeys = derive_sync_subkeys(&rk, &salt)?;
    if subkeys.namespace_id != bundle.namespace_id {
        return Err("Pairing bundle namespaceId does not match derived root key".to_string());
    }

    let pk_b_bytes = verify_joiner_hello(joiner_hello_b64, pairing_secret, &room)?;
    let scrypt_key = derive_pairing_auth_key(pairing_secret, &room)?;

    let sk_a = StaticSecret::from(*sk_a_bytes);
    let pk_a_bytes = PublicKey::from(&sk_a).to_bytes();
    let shared = sk_a.diffie_hellman(&PublicKey::from(pk_b_bytes));
    if !shared.was_contributory() {
        return Err("Rejected non-contributory X25519 peer public key".to_string());
    }
    let wrap_key = derive_x25519_wrap_key(
        shared.as_bytes(),
        &scrypt_key,
        &room,
        &pk_a_bytes,
        &pk_b_bytes,
    )?;

    let mut normalized = bundle.clone();
    normalized.version = PAIRING_BUNDLE_VERSION;
    let plaintext = Zeroizing::new(
        serde_json::to_vec(&normalized)
            .map_err(|e| format!("Failed to serialize pairing bundle: {e}"))?,
    );
    let cipher = Aes256Gcm::new_from_slice(&*wrap_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let mut nonce_bytes = [0u8; SYNC_NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let aad = x25519_bundle_aad(&room, &pk_a_bytes, &pk_b_bytes);
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|e| format!("Pairing bundle encryption failed: {e}"))?;

    let msg = InitiatorBundleMessage {
        role: "initiator_bundle".to_string(),
        pk_a: B64.encode(pk_a_bytes),
        nonce: B64.encode(nonce_bytes),
        ciphertext: B64.encode(ciphertext),
    };
    let json = serde_json::to_vec(&msg)
        .map_err(|e| format!("Failed to serialize initiator_bundle: {e}"))?;
    Ok(B64.encode(json))
}

/// Device B step 3: performs X25519(skB, pkA), derives `wrap_key`, verifies AAD,
/// and unseals `PairingKeyBundle`.
pub fn open_initiator_bundle(
    payload_b64: &str,
    sk_b_bytes: &[u8; 32],
    pairing_secret: &str,
    room_id: &str,
) -> Result<PairingKeyBundle, String> {
    let room = validate_relay_segment(room_id, "room_id")?;
    let env_bytes = B64
        .decode(payload_b64.trim())
        .map_err(|e| format!("Invalid initiator_bundle payload base64: {e}"))?;
    if env_bytes.len() > MAX_RELAY_PAIR_MSG_BYTES {
        return Err("initiator_bundle exceeds maximum allowed size".to_string());
    }
    let msg: InitiatorBundleMessage = serde_json::from_slice(&env_bytes)
        .map_err(|e| format!("Invalid initiator_bundle JSON: {e}"))?;
    if msg.role != "initiator_bundle" {
        return Err("Unexpected pairing message role (expected initiator_bundle)".to_string());
    }
    let pk_a_bytes = decode_32_b64(&msg.pk_a, "pkA")?;
    let nonce_bytes = B64
        .decode(msg.nonce.trim())
        .map_err(|e| format!("Invalid pairing nonce base64: {e}"))?;
    if nonce_bytes.len() != SYNC_NONCE_LEN {
        return Err("Invalid pairing nonce length".to_string());
    }
    let ciphertext = B64
        .decode(msg.ciphertext.trim())
        .map_err(|e| format!("Invalid pairing ciphertext base64: {e}"))?;

    let scrypt_key = derive_pairing_auth_key(pairing_secret, &room)?;
    let sk_b = StaticSecret::from(*sk_b_bytes);
    let pk_b_bytes = PublicKey::from(&sk_b).to_bytes();
    let shared = sk_b.diffie_hellman(&PublicKey::from(pk_a_bytes));
    if !shared.was_contributory() {
        return Err("Rejected non-contributory X25519 initiator public key".to_string());
    }
    let wrap_key = derive_x25519_wrap_key(
        shared.as_bytes(),
        &scrypt_key,
        &room,
        &pk_a_bytes,
        &pk_b_bytes,
    )?;

    let cipher = Aes256Gcm::new_from_slice(&*wrap_key)
        .map_err(|e| format!("Failed to initialize pairing AES-256-GCM: {e}"))?;
    let aad = x25519_bundle_aad(&room, &pk_a_bytes, &pk_b_bytes);
    let plaintext = Zeroizing::new(
        cipher
            .decrypt(
                Nonce::from_slice(&nonce_bytes),
                Payload {
                    msg: &ciphertext,
                    aad: &aad,
                },
            )
            .map_err(|_| {
                "Pairing bundle decryption failed (wrong secret or tampered X25519 transcript)"
                    .to_string()
            })?,
    );

    let bundle: PairingKeyBundle = serde_json::from_slice(&plaintext)
        .map_err(|e| format!("Invalid decrypted pairing bundle JSON: {e}"))?;
    if bundle.version != PAIRING_BUNDLE_VERSION {
        return Err(format!(
            "Unsupported pairing bundle version: {}",
            bundle.version
        ));
    }
    let _ = decode_pairing_bundle_root_key(&bundle)?;
    Ok(bundle)
}
