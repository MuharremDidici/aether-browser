import { describe, expect, it } from 'vitest';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const SCRIPT_PATH = path.resolve(process.cwd(), 'scripts/sign-release-ed25519.mjs');

// RFC 8032 Section 7.1 TEST 1
const RFC8032_TEST1_SEED = '9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60';
const RFC8032_TEST1_PUBKEY = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a';
const RFC8032_TEST1_SIG_HEX =
  'e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155' +
  '5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b';

describe('Release Ed25519 Detached Signing Pipeline', () => {
  it('matches RFC 8032 Test Vector 1 pubkey & signature via CLI', () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-ed25519-test-'));
    try {
      const emptyFile = path.join(tmpDir, 'empty.txt');
      const sigFile = path.join(tmpDir, 'empty.txt.sig');
      fs.writeFileSync(emptyFile, Buffer.alloc(0));

      const pubOut = execFileSync(process.execPath, [SCRIPT_PATH, '--pubkey-env'], {
        env: { ...process.env, AETHER_RELEASE_ED25519_SEED: RFC8032_TEST1_SEED },
        encoding: 'utf8',
      }).trim();
      expect(pubOut).toBe(RFC8032_TEST1_PUBKEY);

      execFileSync(process.execPath, [SCRIPT_PATH, '--sign', emptyFile, sigFile], {
        env: { ...process.env, AETHER_RELEASE_ED25519_SEED: RFC8032_TEST1_SEED },
      });

      const sigBase64 = fs.readFileSync(sigFile, 'utf8').trim();
      expect(Buffer.from(sigBase64, 'base64').toString('hex')).toBe(RFC8032_TEST1_SIG_HEX);

      // Verify authentic empty manifest succeeds
      execFileSync(process.execPath, [
        SCRIPT_PATH,
        '--verify',
        emptyFile,
        sigFile,
        '--pubkey',
        RFC8032_TEST1_PUBKEY,
      ]);

      // Verify tampered manifest fails non-zero
      const tamperedFile = path.join(tmpDir, 'tampered.txt');
      fs.writeFileSync(tamperedFile, 'tampered', 'utf8');
      expect(() =>
        execFileSync(process.execPath, [
          SCRIPT_PATH,
          '--verify',
          tamperedFile,
          sigFile,
          '--pubkey',
          RFC8032_TEST1_PUBKEY,
        ])
      ).toThrow();
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });

  it('signs SHA256SUMS.txt payloads, generates valid keypairs, and rejects invalid seeds', () => {
    const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'aether-ed25519-sums-'));
    try {
      const keygenOut = execFileSync(process.execPath, [SCRIPT_PATH, '--keygen'], {
        encoding: 'utf8',
      });
      expect(keygenOut).toContain('AETHER_RELEASE_ED25519_SEED');

      const sumsFile = path.join(tmpDir, 'SHA256SUMS.txt');
      const sigFile = path.join(tmpDir, 'SHA256SUMS.txt.sig');
      fs.writeFileSync(
        sumsFile,
        `${'a'.repeat(64)}  aether-browser-v2.9.0-windows-x64.exe\n`,
        'ascii'
      );

      execFileSync(process.execPath, [SCRIPT_PATH, '--sign', sumsFile, sigFile], {
        env: { ...process.env, AETHER_RELEASE_ED25519_SEED: RFC8032_TEST1_SEED },
      });
      execFileSync(process.execPath, [
        SCRIPT_PATH,
        '--verify',
        sumsFile,
        sigFile,
        '--pubkey',
        RFC8032_TEST1_PUBKEY,
      ]);

      expect(() =>
        execFileSync(process.execPath, [SCRIPT_PATH, '--pubkey-env'], {
          env: { ...process.env, AETHER_RELEASE_ED25519_SEED: '00'.repeat(32) },
        })
      ).toThrow();
    } finally {
      fs.rmSync(tmpDir, { recursive: true, force: true });
    }
  });
});
