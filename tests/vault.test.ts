import * as fs from 'node:fs/promises';
import * as os from 'node:os';
import * as path from 'node:path';
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { PasswordVault } from '../src/main/security/vault';

describe('PasswordVault (AES-256-GCM + scrypt)', () => {
  let tempDir: string;
  let vault: PasswordVault;

  beforeEach(async () => {
    tempDir = await fs.mkdtemp(path.join(os.tmpdir(), 'aether-vault-test-'));
    vault = new PasswordVault(tempDir, 15);
    await vault.initialize();
  });

  afterEach(async () => {
    vault.dispose();
    await fs.rm(tempDir, { recursive: true, force: true });
  });

  it('rejects weak/short master passwords during setup and initializes properly with valid password', async () => {
    expect(vault.getStatus().initialized).toBe(false);
    expect(vault.getStatus().unlocked).toBe(false);

    expect(await vault.setup('')).toBe(false);
    expect(await vault.setup('123')).toBe(false);

    expect(await vault.setup('S3cur3-M@ster-P@ss!')).toBe(true);
    const status = vault.getStatus();
    expect(status.initialized).toBe(true);
    expect(status.unlocked).toBe(true);
    expect(status.entryCount).toBe(0);
  });

  it('encrypts entries on disk (no plaintext leakage) and decrypts cleanly after lock/unlock', async () => {
    const masterPw = 'Correct-Horse-Battery-Staple-99!';
    await vault.setup(masterPw);

    const summary = await vault.addEntry({
      title: 'GitHub',
      origin: 'https://github.com',
      username: 'alice@example.com',
      password: 'UltraSecretGitHubPassword!2026',
      notes: '2FA recovery codes stored safely',
    });

    expect(summary.id).toBeTruthy();
    expect(summary.title).toBe('GitHub');
    expect('password' in summary).toBe(false);

    // Verify ciphertext file on disk does NOT contain plaintext secret or username
    const rawFile = await fs.readFile(path.join(tempDir, 'vault.enc.json'), 'utf8');
    expect(rawFile).not.toContain('UltraSecretGitHubPassword!2026');
    expect(rawFile).not.toContain('alice@example.com');
    expect(rawFile).not.toContain('2FA recovery codes');

    // Lock clears in-memory data and prevents access
    vault.lock();
    expect(vault.isUnlocked()).toBe(false);
    expect(vault.getEntry(summary.id)).toBeNull();
    expect(vault.listMetadata()).toEqual([]);
    await expect(
      vault.addEntry({
        title: 'Blocked',
        origin: 'https://blocked.example',
        username: 'u',
        password: 'p',
      }),
    ).rejects.toThrow(/locked/i);

    // Wrong master password is rejected
    expect(await vault.unlock('Wrong-Master-Password!')).toBe(false);
    expect(vault.isUnlocked()).toBe(false);

    // New vault instance loading from disk unlocks with correct password
    const vault2 = new PasswordVault(tempDir, 15);
    await vault2.initialize();
    expect(vault2.getStatus().initialized).toBe(true);
    expect(vault2.getStatus().entryCount).toBe(1);
    expect(await vault2.unlock(masterPw)).toBe(true);

    const decrypted = vault2.getEntry(summary.id);
    expect(decrypted).not.toBeNull();
    expect(decrypted?.username).toBe('alice@example.com');
    expect(decrypted?.password).toBe('UltraSecretGitHubPassword!2026');
    expect(decrypted?.notes).toBe('2FA recovery codes stored safely');
    vault2.dispose();
  });

  it('detects tampering of ciphertext or GCM authTag and refuses to unlock', async () => {
    const masterPw = 'Tamper-Test-Master-Key-42!';
    await vault.setup(masterPw);
    await vault.addEntry({
      title: 'Bank',
      origin: 'https://bank.example.com',
      username: 'user1',
      password: 'BankPassword#99',
    });
    vault.lock();

    const filePath = path.join(tempDir, 'vault.enc.json');
    const originalRaw = await fs.readFile(filePath, 'utf8');

    // 1. Tamper with entry ciphertext
    const parsed1 = JSON.parse(originalRaw);
    const ctBuf = Buffer.from(parsed1.entries[0].encrypted.ciphertext, 'base64');
    ctBuf[0] ^= 0xff;
    parsed1.entries[0].encrypted.ciphertext = ctBuf.toString('base64');
    await fs.writeFile(filePath, JSON.stringify(parsed1), 'utf8');

    const tamperedCtVault = new PasswordVault(tempDir, 15);
    await tamperedCtVault.initialize();
    expect(await tamperedCtVault.unlock(masterPw)).toBe(false);
    expect(tamperedCtVault.isUnlocked()).toBe(false);
    tamperedCtVault.dispose();

    // 2. Tamper with verifier authTag
    const parsed2 = JSON.parse(originalRaw);
    const tagBuf = Buffer.from(parsed2.verifier.authTag, 'base64');
    tagBuf[0] ^= 0xaa;
    parsed2.verifier.authTag = tagBuf.toString('base64');
    await fs.writeFile(filePath, JSON.stringify(parsed2), 'utf8');

    const tamperedTagVault = new PasswordVault(tempDir, 15);
    await tamperedTagVault.initialize();
    expect(await tamperedTagVault.unlock(masterPw)).toBe(false);
    expect(tamperedTagVault.isUnlocked()).toBe(false);
    tamperedTagVault.dispose();
  });

  it('supports full CRUD operations and subdomain/origin matching', async () => {
    await vault.setup('Crud-Master-Password-123!');

    const e1 = await vault.saveEntry({
      title: 'GitHub Main',
      origin: 'https://github.com/login',
      username: 'dev1',
      password: 'pw1',
    });
    const e2 = await vault.saveEntry({
      title: 'GitHub Gist',
      origin: 'https://gist.github.com',
      username: 'dev2',
      password: 'pw2',
    });
    await vault.saveEntry({
      title: 'GitLab',
      origin: 'https://gitlab.com',
      username: 'dev3',
      password: 'pw3',
    });

    // Origin matching includes exact & subdomain matches, excludes unrelated domains
    const ghMatches = vault.getEntriesForOrigin('https://github.com/settings');
    expect(ghMatches.map((e) => e.username).sort()).toEqual(['dev1', 'dev2']);

    const metaFiltered = vault.listMetadata('gitlab.com');
    expect(metaFiltered).toHaveLength(1);
    expect(metaFiltered[0].username).toBe('dev3');

    // Update via saveEntry upsert
    const updated = await vault.saveEntry({
      id: e1.id,
      title: 'GitHub Updated',
      origin: 'https://github.com',
      username: 'dev1-new',
      password: 'pw1-rotated',
    });
    expect(updated.id).toBe(e1.id);
    expect(vault.getEntry(e1.id)?.password).toBe('pw1-rotated');

    // Delete
    expect(await vault.deleteEntry(e2.id)).toBe(true);
    expect(await vault.deleteEntry('non-existent-id')).toBe(false);
    expect(vault.getStatus().entryCount).toBe(2);
  });

  it('generates high-entropy passwords honoring length bounds and character class constraints', () => {
    const defaultPw = vault.generatePassword();
    expect(defaultPw).toHaveLength(20);
    expect(/[a-z]/.test(defaultPw)).toBe(true);
    expect(/[A-Z]/.test(defaultPw)).toBe(true);
    expect(/[0-9]/.test(defaultPw)).toBe(true);
    expect(/[^a-zA-Z0-9]/.test(defaultPw)).toBe(true);

    // Length clamping: min 8, max 128
    expect(vault.generatePassword(2)).toHaveLength(8);
    expect(vault.generatePassword(500)).toHaveLength(128);

    // Options disabled
    const lowerOnly = vault.generatePassword(24, {
      uppercase: false,
      numbers: false,
      symbols: false,
    });
    expect(lowerOnly).toHaveLength(24);
    expect(/^[a-z]+$/.test(lowerOnly)).toBe(true);

    // Uniqueness check across 20 generated passwords
    const unique = new Set(Array.from({ length: 20 }, () => vault.generatePassword(24)));
    expect(unique.size).toBe(20);
  });
});
