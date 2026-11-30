import * as crypto from 'node:crypto';
import * as fs from 'node:fs/promises';
import * as path from 'node:path';
import type { VaultEntry, VaultEntrySummary, VaultStatus } from '../../shared/security-types';

const VAULT_VERSION = 1;
const SCRYPT_N = 16384;
const SCRYPT_R = 8;
const SCRYPT_P = 1;
const KEY_LENGTH = 32; // 256-bit AES key
const IV_LENGTH = 12; // 96-bit GCM nonce
const SALT_LENGTH = 32;
const VERIFIER_PLAINTEXT = 'aether-vault-v1-verified';
const DEFAULT_AUTO_LOCK_MINUTES = 15;

interface EncryptedBlob {
  iv: string; // base64
  authTag: string; // base64
  ciphertext: string; // base64
}

interface PersistedVaultEntry {
  id: string;
  encrypted: EncryptedBlob;
}

interface PersistedVaultFile {
  version: number;
  kdf: {
    algorithm: 'scrypt';
    salt: string; // base64
    N: number;
    r: number;
    p: number;
    keyLen: number;
  };
  verifier: EncryptedBlob;
  entries: PersistedVaultEntry[];
  updatedAt: number;
}

export interface PasswordGeneratorOptions {
  symbols?: boolean;
  numbers?: boolean;
  uppercase?: boolean;
}

export type VaultEntryInput = Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string };

function normalizeOriginKey(input: string): string {
  const trimmed = input.trim().toLowerCase();
  if (!trimmed) return '';
  try {
    const parsed = trimmed.includes('://') ? new URL(trimmed) : new URL(`https://${trimmed}`);
    return parsed.hostname.toLowerCase();
  } catch {
    return trimmed;
  }
}

function deriveKeyAsync(password: string, salt: Buffer, N = SCRYPT_N, r = SCRYPT_R, p = SCRYPT_P): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    crypto.scrypt(password, salt, KEY_LENGTH, { N, r, p }, (err, derivedKey) => {
      if (err) {
        reject(err);
      } else {
        resolve(derivedKey);
      }
    });
  });
}

function encryptAesGcm(plaintext: string, key: Buffer): EncryptedBlob {
  const iv = crypto.randomBytes(IV_LENGTH);
  const cipher = crypto.createCipheriv('aes-256-gcm', key, iv);
  const encrypted = Buffer.concat([cipher.update(plaintext, 'utf8'), cipher.final()]);
  const authTag = cipher.getAuthTag();
  return {
    iv: iv.toString('base64'),
    authTag: authTag.toString('base64'),
    ciphertext: encrypted.toString('base64'),
  };
}

function decryptAesGcm(blob: EncryptedBlob, key: Buffer): string {
  const iv = Buffer.from(blob.iv, 'base64');
  const authTag = Buffer.from(blob.authTag, 'base64');
  const ciphertext = Buffer.from(blob.ciphertext, 'base64');
  const decipher = crypto.createDecipheriv('aes-256-gcm', key, iv);
  decipher.setAuthTag(authTag);
  const decrypted = Buffer.concat([decipher.update(ciphertext), decipher.final()]);
  return decrypted.toString('utf8');
}

function toSummary(entry: VaultEntry): VaultEntrySummary {
  const { password: _password, ...summary } = entry;
  return { ...summary };
}

export class PasswordVault {
  private readonly userDataPath: string;
  private readonly vaultFilePath: string;
  private readonly autoLockMinutes: number;

  private initialized = false;
  private usesSafeStorage = false;
  private persisted: PersistedVaultFile | null = null;
  private derivedKey: Buffer | null = null;
  private entries = new Map<string, VaultEntry>();
  private autoLockTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(userDataPath: string, autoLockMinutes = DEFAULT_AUTO_LOCK_MINUTES) {
    this.userDataPath = userDataPath;
    this.vaultFilePath = path.join(userDataPath, 'vault.enc.json');
    this.autoLockMinutes = autoLockMinutes;
  }

  public async initialize(): Promise<void> {
    this.usesSafeStorage = await this.detectSafeStorage();

    try {
      const raw = await fs.readFile(this.vaultFilePath, 'utf8');
      const parsed = JSON.parse(raw) as PersistedVaultFile;
      if (
        parsed &&
        parsed.version === VAULT_VERSION &&
        parsed.kdf?.salt &&
        parsed.verifier?.ciphertext &&
        Array.isArray(parsed.entries)
      ) {
        this.persisted = parsed;
        this.initialized = true;
      }
    } catch {
      // Vault does not exist yet
      this.persisted = null;
      this.initialized = false;
    }
  }

  public getStatus(): VaultStatus {
    return {
      initialized: this.initialized,
      unlocked: this.isUnlocked(),
      entryCount: this.isUnlocked()
        ? this.entries.size
        : (this.persisted?.entries.length ?? 0),
      usesSafeStorage: this.usesSafeStorage,
      autoLockMinutes: this.autoLockMinutes,
    };
  }

  public isUnlocked(): boolean {
    return this.derivedKey !== null;
  }

  /**
   * Initializes a brand-new encrypted vault with a master password.
   * Rejects empty/short master passwords (< 4 chars).
   */
  public async setup(masterPassword: string): Promise<boolean> {
    if (!masterPassword || masterPassword.length < 4) {
      return false;
    }

    const salt = crypto.randomBytes(SALT_LENGTH);
    const key = await deriveKeyAsync(masterPassword, salt);

    this.zeroKey();
    this.derivedKey = key;
    this.entries.clear();
    this.initialized = true;

    const verifier = encryptAesGcm(VERIFIER_PLAINTEXT, key);
    this.persisted = {
      version: VAULT_VERSION,
      kdf: {
        algorithm: 'scrypt',
        salt: salt.toString('base64'),
        N: SCRYPT_N,
        r: SCRYPT_R,
        p: SCRYPT_P,
        keyLen: KEY_LENGTH,
      },
      verifier,
      entries: [],
      updatedAt: Date.now(),
    };

    await this.persistAtomic();
    this.resetAutoLockTimer();
    return true;
  }

  /**
   * Unlocks an existing vault using the master password.
   * Verifies the GCM authentication tag before decrypting entries.
   */
  public async unlock(masterPassword: string): Promise<boolean> {
    if (!masterPassword) return false;

    if (!this.persisted) {
      await this.initialize();
    }
    if (!this.persisted) {
      return false;
    }

    const salt = Buffer.from(this.persisted.kdf.salt, 'base64');
    const candidateKey = await deriveKeyAsync(
      masterPassword,
      salt,
      this.persisted.kdf.N,
      this.persisted.kdf.r,
      this.persisted.kdf.p,
    );

    try {
      const verified = decryptAesGcm(this.persisted.verifier, candidateKey);
      if (verified !== VERIFIER_PLAINTEXT) {
        candidateKey.fill(0);
        return false;
      }

      const decryptedEntries = new Map<string, VaultEntry>();
      for (const item of this.persisted.entries) {
        const json = decryptAesGcm(item.encrypted, candidateKey);
        const entry = JSON.parse(json) as VaultEntry;
        decryptedEntries.set(entry.id, entry);
      }

      this.zeroKey();
      this.derivedKey = candidateKey;
      this.entries = decryptedEntries;
      this.resetAutoLockTimer();
      return true;
    } catch {
      candidateKey.fill(0);
      return false;
    }
  }

  /**
   * Locks the vault immediately and zeroes the derived key buffer in memory.
   */
  public lock(): void {
    this.clearAutoLockTimer();
    this.zeroKey();
    this.entries.clear();
  }

  public async addEntry(entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'>): Promise<VaultEntrySummary> {
    this.assertUnlocked();
    const now = Date.now();
    const created: VaultEntry = {
      id: crypto.randomUUID(),
      title: entry.title.trim(),
      origin: entry.origin.trim(),
      username: entry.username.trim(),
      password: entry.password,
      notes: entry.notes,
      createdAt: now,
      updatedAt: now,
      lastUsedAt: entry.lastUsedAt,
    };

    this.entries.set(created.id, created);
    await this.syncAndPersist();
    this.resetAutoLockTimer();
    return toSummary(created);
  }

  public async updateEntry(
    id: string,
    patch: Partial<Omit<VaultEntry, 'id' | 'createdAt'>>,
  ): Promise<VaultEntrySummary | null> {
    this.assertUnlocked();
    const existing = this.entries.get(id);
    if (!existing) return null;

    const updated: VaultEntry = {
      ...existing,
      ...patch,
      id: existing.id,
      createdAt: existing.createdAt,
      updatedAt: Date.now(),
    };

    this.entries.set(id, updated);
    await this.syncAndPersist();
    this.resetAutoLockTimer();
    return toSummary(updated);
  }

  /**
   * Upsert helper matching `ISecurityManager.saveVaultEntry`.
   */
  public async saveEntry(input: VaultEntryInput): Promise<VaultEntrySummary> {
    this.assertUnlocked();
    if (input.id && this.entries.has(input.id)) {
      const updated = await this.updateEntry(input.id, {
        title: input.title,
        origin: input.origin,
        username: input.username,
        password: input.password,
        notes: input.notes,
        lastUsedAt: input.lastUsedAt,
      });
      if (updated) return updated;
    }
    return this.addEntry({
      title: input.title,
      origin: input.origin,
      username: input.username,
      password: input.password,
      notes: input.notes,
      lastUsedAt: input.lastUsedAt,
    });
  }

  public async deleteEntry(id: string): Promise<boolean> {
    this.assertUnlocked();
    const existed = this.entries.delete(id);
    if (!existed) return false;
    await this.syncAndPersist();
    this.resetAutoLockTimer();
    return true;
  }

  public getEntry(id: string): VaultEntry | null {
    if (!this.isUnlocked()) return null;
    const entry = this.entries.get(id);
    if (!entry) return null;
    this.resetAutoLockTimer();
    return { ...entry };
  }

  public getEntriesForOrigin(origin: string): VaultEntry[] {
    if (!this.isUnlocked()) return [];
    const target = normalizeOriginKey(origin);
    if (!target) return [];

    this.resetAutoLockTimer();
    const matches: VaultEntry[] = [];
    for (const entry of this.entries.values()) {
      const entryHost = normalizeOriginKey(entry.origin);
      if (entryHost === target || entryHost.endsWith(`.${target}`) || target.endsWith(`.${entryHost}`)) {
        matches.push({ ...entry });
      }
    }
    return matches.sort((a, b) => b.updatedAt - a.updatedAt);
  }

  public listMetadata(origin?: string): VaultEntrySummary[] {
    if (!this.isUnlocked()) return [];
    this.resetAutoLockTimer();

    const target = origin ? normalizeOriginKey(origin) : null;
    const result: VaultEntrySummary[] = [];
    for (const entry of this.entries.values()) {
      if (target) {
        const entryHost = normalizeOriginKey(entry.origin);
        if (entryHost !== target && !entryHost.endsWith(`.${target}`) && !target.endsWith(`.${entryHost}`)) {
          continue;
        }
      }
      result.push(toSummary(entry));
    }
    return result.sort((a, b) => b.updatedAt - a.updatedAt);
  }

  /**
   * Generates a cryptographically strong password using unbiased `crypto.randomInt()`.
   */
  public generatePassword(length = 20, options: PasswordGeneratorOptions = {}): string {
    const clampedLength = Math.max(8, Math.min(128, Math.floor(length)));
    const useUppercase = options.uppercase ?? true;
    const useNumbers = options.numbers ?? true;
    const useSymbols = options.symbols ?? true;

    const lower = 'abcdefghijkmnopqrstuvwxyz';
    const upper = 'ABCDEFGHJKLMNPQRSTUVWXYZ';
    const digits = '23456789';
    const symbols = '!@#$%^&*()-_=+[]{};:,.?';

    const pools: string[] = [lower];
    if (useUppercase) pools.push(upper);
    if (useNumbers) pools.push(digits);
    if (useSymbols) pools.push(symbols);

    const allChars = pools.join('');
    const chars: string[] = [];

    // Guarantee at least one character from each enabled class
    for (const pool of pools) {
      chars.push(pool[crypto.randomInt(0, pool.length)]);
    }

    while (chars.length < clampedLength) {
      chars.push(allChars[crypto.randomInt(0, allChars.length)]);
    }

    // Fisher-Yates shuffle using CSPRNG
    for (let i = chars.length - 1; i > 0; i -= 1) {
      const j = crypto.randomInt(0, i + 1);
      const tmp = chars[i];
      chars[i] = chars[j];
      chars[j] = tmp;
    }

    return chars.join('');
  }

  public dispose(): void {
    this.lock();
  }

  private assertUnlocked(): void {
    if (!this.derivedKey || !this.persisted) {
      throw new Error('Password vault is locked');
    }
  }

  private async syncAndPersist(): Promise<void> {
    if (!this.derivedKey || !this.persisted) {
      throw new Error('Password vault is locked');
    }

    const encryptedEntries: PersistedVaultEntry[] = [];
    for (const entry of this.entries.values()) {
      encryptedEntries.push({
        id: entry.id,
        // Fresh random 12-byte IV per entry on every save
        encrypted: encryptAesGcm(JSON.stringify(entry), this.derivedKey),
      });
    }

    // Re-encrypt verifier with a fresh IV as well
    this.persisted = {
      ...this.persisted,
      verifier: encryptAesGcm(VERIFIER_PLAINTEXT, this.derivedKey),
      entries: encryptedEntries,
      updatedAt: Date.now(),
    };

    await this.persistAtomic();
  }

  private async persistAtomic(): Promise<void> {
    if (!this.persisted) return;
    await fs.mkdir(this.userDataPath, { recursive: true });
    const tmpPath = `${this.vaultFilePath}.${crypto.randomBytes(4).toString('hex')}.tmp`;
    await fs.writeFile(tmpPath, JSON.stringify(this.persisted, null, 2), { encoding: 'utf8', mode: 0o600 });
    await fs.rename(tmpPath, this.vaultFilePath);
  }

  private zeroKey(): void {
    if (this.derivedKey) {
      this.derivedKey.fill(0);
      this.derivedKey = null;
    }
  }

  private resetAutoLockTimer(): void {
    this.clearAutoLockTimer();
    if (this.autoLockMinutes <= 0) return;

    this.autoLockTimer = setTimeout(() => {
      this.lock();
    }, this.autoLockMinutes * 60 * 1000);

    if (typeof this.autoLockTimer.unref === 'function') {
      this.autoLockTimer.unref();
    }
  }

  private clearAutoLockTimer(): void {
    if (this.autoLockTimer) {
      clearTimeout(this.autoLockTimer);
      this.autoLockTimer = null;
    }
  }

  private async detectSafeStorage(): Promise<boolean> {
    try {
      const electron = await import('electron');
      return Boolean(electron.safeStorage && typeof electron.safeStorage.isEncryptionAvailable === 'function' && electron.safeStorage.isEncryptionAvailable());
    } catch {
      return false;
    }
  }
}
