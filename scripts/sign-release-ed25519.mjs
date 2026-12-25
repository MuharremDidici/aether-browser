#!/usr/bin/env node
/**
 * Pure Node.js Ed25519 release manifest signing utility for Aether Browser.
 * Zero third-party dependencies — relies strictly on built-in `node:crypto`.
 *
 * Compatible 1:1 with `crates/aether-app/src/updater.rs` (`verify_sha256_sums_detached_sig`).
 */
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

// ASN.1 PKCS#8 wrapper prefix for raw 32-byte RFC 8410 Ed25519 private seed.
const ED25519_PKCS8_PREFIX = Buffer.from('302e020100300506032b657004220420', 'hex');

/**
 * Validates and decodes a 32-byte lowercase/uppercase hex string.
 * @param {string} raw
 * @param {number} expectedBytes
 * @param {string} label
 * @returns {Buffer}
 */
export function decodeExactHex(raw, expectedBytes, label) {
  const trimmed = String(raw ?? '').trim();
  const expectedChars = expectedBytes * 2;
  if (!/^[0-9a-fA-F]+$/.test(trimmed) || trimmed.length !== expectedChars) {
    throw new Error(`${label} must be exactly ${expectedChars} hex characters`);
  }
  const buf = Buffer.from(trimmed, 'hex');
  if (buf.length !== expectedBytes) {
    throw new Error(`${label} decoded length mismatch`);
  }
  if (buf.every((b) => b === 0)) {
    throw new Error(`${label} cannot be all zeros`);
  }
  return buf;
}

/**
 * Builds Node KeyObjects (private + public) from a 32-byte Ed25519 seed.
 * @param {string} seedHex
 */
export function keyPairFromSeedHex(seedHex) {
  const seed = decodeExactHex(seedHex, 32, 'Ed25519 seed');
  const pkcs8 = Buffer.concat([ED25519_PKCS8_PREFIX, seed]);
  const privateKey = crypto.createPrivateKey({
    key: pkcs8,
    format: 'der',
    type: 'pkcs8',
  });
  const publicKey = crypto.createPublicKey(privateKey);
  return { privateKey, publicKey };
}

/**
 * Builds a Node PublicKey from a 64-char hex raw 32-byte Ed25519 public key.
 * @param {string} pubkeyHex
 */
export function publicKeyFromHex(pubkeyHex) {
  const rawPub = decodeExactHex(pubkeyHex, 32, 'Ed25519 public key');
  // RFC 8410 SubjectPublicKeyInfo wrapper for 32-byte Ed25519 public key
  const spkiPrefix = Buffer.from('302a300506032b6570032100', 'hex');
  return crypto.createPublicKey({
    key: Buffer.concat([spkiPrefix, rawPub]),
    format: 'der',
    type: 'spki',
  });
}

/**
 * Derives the raw 32-byte lowercase hex public key from a 64-char hex seed.
 * @param {string} seedHex
 * @returns {string}
 */
export function derivePublicKeyHexFromSeedHex(seedHex) {
  const { publicKey } = keyPairFromSeedHex(seedHex);
  const spki = publicKey.export({ type: 'spki', format: 'der' });
  return spki.subarray(spki.length - 32).toString('hex');
}

/**
 * Signs exact message bytes with a 32-byte hex seed and returns base64 signature.
 * Self-verifies before returning.
 * @param {Buffer | Uint8Array} messageBytes
 * @param {string} seedHex
 * @returns {Buffer} 64-byte raw Ed25519 signature
 */
export function signBytesWithSeedHex(messageBytes, seedHex) {
  const { privateKey, publicKey } = keyPairFromSeedHex(seedHex);
  const sig = crypto.sign(null, messageBytes, privateKey);
  if (!crypto.verify(null, messageBytes, publicKey, sig)) {
    throw new Error('Ed25519 self-verification failed');
  }
  return sig;
}

/**
 * Parses raw 64-byte, base64, or 128-hex detached signature bytes.
 * @param {Buffer} sigFileBytes
 * @returns {Buffer}
 */
export function parseDetachedSignature(sigFileBytes) {
  if (sigFileBytes.length === 64) {
    return sigFileBytes;
  }
  const text = sigFileBytes.toString('utf8').trim();
  if (!text) {
    throw new Error('Detached signature file is empty');
  }
  if (text.length === 128 && /^[0-9a-fA-F]+$/.test(text)) {
    return Buffer.from(text, 'hex');
  }
  // Strictly validate canonical RFC 4648 base64 (reject non-base64 chars, whitespace, and bad padding).
  if (text.length % 4 !== 0 || !/^[A-Za-z0-9+/]+={0,2}$/.test(text)) {
    throw new Error(`Unsupported detached Ed25519 signature format (${sigFileBytes.length} bytes)`);
  }
  const b64 = Buffer.from(text, 'base64');
  if (b64.length === 64 && b64.toString('base64') === text) {
    return b64;
  }
  throw new Error(`Unsupported detached Ed25519 signature format (${sigFileBytes.length} bytes)`);
}

/**
 * Verifies exact message bytes against a detached signature and 64-char hex pubkey.
 * @param {Buffer | Uint8Array} messageBytes
 * @param {Buffer} sigFileBytes
 * @param {string} pubkeyHex
 * @returns {boolean}
 */
export function verifyDetachedSignature(messageBytes, sigFileBytes, pubkeyHex) {
  const publicKey = publicKeyFromHex(pubkeyHex);
  const sig = parseDetachedSignature(sigFileBytes);
  return crypto.verify(null, messageBytes, publicKey, sig);
}

function getSeedFromEnv() {
  const seed = process.env.AETHER_RELEASE_ED25519_SEED ?? '';
  if (!seed.trim()) {
    throw new Error('AETHER_RELEASE_ED25519_SEED environment variable is not set');
  }
  return seed.trim();
}

function runCli(argv) {
  const args = argv.slice(2);
  const cmd = args[0];

  if (cmd === '--keygen') {
    const seedHex = crypto.randomBytes(32).toString('hex');
    const pubkeyHex = derivePublicKeyHexFromSeedHex(seedHex);
    console.log('Generated Aether Release Ed25519 Signing Keypair:');
    console.log(`  Public Key (64 hex): ${pubkeyHex}`);
    console.log(`  Private Seed (keep secret, add to GitHub Repo Secret AETHER_RELEASE_ED25519_SEED):`);
    console.log(`  ${seedHex}`);
    return;
  }

  if (cmd === '--pubkey-env') {
    const seedHex = getSeedFromEnv();
    const pubkeyHex = derivePublicKeyHexFromSeedHex(seedHex);
    process.stdout.write(`${pubkeyHex}\n`);
    return;
  }

  if (cmd === '--sign') {
    const inputPath = args[1];
    const sigOutPath = args[2];
    if (!inputPath || !sigOutPath) {
      throw new Error('Usage: sign-release-ed25519.mjs --sign <input-file> <sig-out-file>');
    }
    const seedHex = getSeedFromEnv();
    const msgBytes = fs.readFileSync(inputPath);
    const rawSig = signBytesWithSeedHex(msgBytes, seedHex);
    const outDir = path.dirname(path.resolve(sigOutPath));
    fs.mkdirSync(outDir, { recursive: true });
    fs.writeFileSync(sigOutPath, `${rawSig.toString('base64')}\n`, 'ascii');
    return;
  }

  if (cmd === '--verify') {
    const inputPath = args[1];
    const sigPath = args[2];
    const pubkeyIdx = args.indexOf('--pubkey');
    const pubkeyHex = pubkeyIdx !== -1 ? args[pubkeyIdx + 1] : process.env.AETHER_RELEASE_ED25519_PUBKEY;
    if (!inputPath || !sigPath || !pubkeyHex) {
      throw new Error(
        'Usage: sign-release-ed25519.mjs --verify <input-file> <sig-file> --pubkey <64-hex>'
      );
    }
    const msgBytes = fs.readFileSync(inputPath);
    const sigBytes = fs.readFileSync(sigPath);
    if (!verifyDetachedSignature(msgBytes, sigBytes, pubkeyHex)) {
      throw new Error('Detached Ed25519 signature verification failed');
    }
    return;
  }

  throw new Error(
    'Unknown command. Expected one of: --keygen | --pubkey-env | --sign <in> <out> | --verify <in> <sig> --pubkey <hex>'
  );
}

const isEntrypoint =
  process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;

if (isEntrypoint) {
  try {
    runCli(process.argv);
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(1);
  }
}
