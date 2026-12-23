import type { AetherAPI } from '@shared/ipc';
import type {
  PasskeyAlgorithm,
  SshKeyAlgorithm,
  VaultApiSecretSummary,
  VaultPasskeySummary,
  VaultSshKeySummary,
} from '@shared/types';
import type {
  InlineAutofillKind,
  InlineAutofillResult,
  PasswordGenOptions,
  TotpCode,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultBreachEntry,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultExportResult,
  VaultFillGeneratedResult,
  VaultHealthIssue,
  VaultHealthReport,
  VaultHelloStatus,
  VaultImportResult,
  VaultModeActionResult,
  VaultSetupModePayload,
  VaultStatus,
  VaultSwitchModePayload,
} from '@shared/security-types';
import {
  detectCardBrand,
  normalizeForgetfulDomain,
  type PreviewFallbackState,
} from './state';
import {
  createPasswordString,
  entryDedupeKey,
  escapeCsvCell,
  generatePreviewRecoveryKey,
  normalizeCategory,
  normalizeRecoveryKey,
  normalizeTags,
  parseImportItems,
} from './vaultHelpers';

export type PreviewVaultDomain = Pick<AetherAPI, 'vault'>;

export function createVaultDomain(state: PreviewFallbackState): PreviewVaultDomain {
  return {
    vault: {
      async getStatus(): Promise<VaultStatus> {
        return state.getVaultStatusSnapshot();
      },
      async setup(masterPassword: string) {
        state.vaultInitialized = true;
        state.vaultUnlocked = true;
        state.vaultMasterPassword = masterPassword;
        state.vaultProtectionMode = 'master-password';
        state.vaultRequireVerifyOnReveal = false;
        state.vaultRecoveryKey = generatePreviewRecoveryKey();
        state.vaultHelloEnabled = false;
        state.vaultHelloClearOnLock = false;
        state.emitVaultStatus();
        return true;
      },
      async setupMode(payload: VaultSetupModePayload): Promise<VaultModeActionResult> {
        if (payload.mode === 'master-password') {
          if (!payload.masterPassword || payload.masterPassword.length < 10) {
            return { ok: false, error: 'Master password must be at least 10 characters' };
          }
          state.vaultMasterPassword = payload.masterPassword;
          state.vaultHelloEnabled = Boolean(payload.enableHello);
        } else if (payload.mode === 'device-hello') {
          state.vaultMasterPassword = '';
          state.vaultHelloEnabled = true;
        } else if (payload.mode === 'device-seamless') {
          state.vaultMasterPassword = '';
          state.vaultHelloEnabled = Boolean(payload.enableHello);
        } else {
          return { ok: false, error: 'Invalid vault protection mode' };
        }

        const recoveryKey = generatePreviewRecoveryKey();
        state.vaultInitialized = true;
        state.vaultUnlocked = true;
        state.vaultProtectionMode = payload.mode;
        state.vaultRecoveryKey = recoveryKey;
        state.vaultRequireVerifyOnReveal = Boolean(payload.requireVerifyOnReveal);
        state.vaultHelloClearOnLock = false;
        state.emitVaultStatus();
        return {
          ok: true,
          status: state.getVaultStatusSnapshot(),
          recoveryKey,
        };
      },
      async switchMode(payload: VaultSwitchModePayload): Promise<VaultModeActionResult> {
        if (!state.vaultInitialized) {
          return { ok: false, error: 'Vault is not initialized' };
        }

        const currentMode = state.vaultProtectionMode;
        const needsCurrentPassword =
          currentMode === 'master-password' &&
          (!state.vaultUnlocked ||
            payload.targetMode !== 'master-password' ||
            payload.newPassword !== undefined ||
            payload.currentPassword !== undefined);

        if (needsCurrentPassword && payload.currentPassword !== state.vaultMasterPassword) {
          return { ok: false, error: 'Current master password is incorrect' };
        }

        if (payload.targetMode === 'master-password') {
          if (currentMode !== 'master-password' || payload.newPassword !== undefined) {
            if (!payload.newPassword || payload.newPassword.length < 10) {
              return { ok: false, error: 'Master password must be at least 10 characters' };
            }
            state.vaultMasterPassword = payload.newPassword;
          }
          if (payload.enableHello !== undefined) {
            state.vaultHelloEnabled = Boolean(payload.enableHello);
          }
        } else if (payload.targetMode === 'device-hello') {
          state.vaultMasterPassword = '';
          state.vaultHelloEnabled = true;
        } else if (payload.targetMode === 'device-seamless') {
          state.vaultMasterPassword = '';
          state.vaultHelloEnabled =
            payload.enableHello !== undefined ? Boolean(payload.enableHello) : false;
        } else {
          return { ok: false, error: 'Invalid vault protection mode' };
        }

        if (payload.requireVerifyOnReveal !== undefined) {
          state.vaultRequireVerifyOnReveal = Boolean(payload.requireVerifyOnReveal);
        }
        state.vaultProtectionMode = payload.targetMode;
        state.vaultUnlocked = true;
        if (!state.vaultRecoveryKey) {
          state.vaultRecoveryKey = generatePreviewRecoveryKey();
        }
        state.emitVaultStatus();
        return {
          ok: true,
          status: state.getVaultStatusSnapshot(),
          recoveryKey: state.vaultRecoveryKey,
        };
      },
      async unlock(masterPassword: string) {
        if (!state.vaultInitialized || !state.vaultMasterPassword) {
          return false;
        }
        if (masterPassword !== state.vaultMasterPassword) {
          return false;
        }
        state.vaultUnlocked = true;
        state.emitVaultStatus();
        return true;
      },
      async unlockDevice(recoveryKey?: string): Promise<boolean> {
        if (!state.vaultInitialized) {
          return false;
        }
        if (recoveryKey !== undefined && recoveryKey.trim().length > 0) {
          if (!state.vaultRecoveryKey) return false;
          if (normalizeRecoveryKey(recoveryKey) !== normalizeRecoveryKey(state.vaultRecoveryKey)) {
            return false;
          }
          state.vaultUnlocked = true;
          state.emitVaultStatus();
          return true;
        }
        if (
          state.vaultProtectionMode === 'device-seamless' ||
          state.vaultProtectionMode === 'device-hello'
        ) {
          state.vaultUnlocked = true;
          state.emitVaultStatus();
          return true;
        }
        return false;
      },
      async lock() {
        state.vaultUnlocked = false;
        if (state.vaultHelloClearOnLock) {
          state.vaultHelloEnabled = false;
        }
        state.emitVaultStatus();
      },
      async setAutoLock(minutes: number): Promise<VaultStatus> {
        const clamped = Number.isFinite(minutes)
          ? Math.max(0, Math.min(1440, Math.round(minutes)))
          : 15;
        state.vaultAutoLockMinutes = clamped;
        state.settings = { ...state.settings, vaultAutoLockMinutes: clamped };
        state.emitSettings();
        state.emitVaultStatus();
        return state.getVaultStatusSnapshot();
      },
      async changeMasterPassword(currentPassword: string, newPassword: string) {
        if (!state.vaultInitialized) {
          return { ok: false, error: 'Vault is not initialized' };
        }
        if (state.vaultMasterPassword && currentPassword !== state.vaultMasterPassword) {
          return { ok: false, error: 'Current master password is incorrect' };
        }
        if (!newPassword || newPassword.length < 10) {
          return { ok: false, error: 'New master password must be at least 10 characters' };
        }
        state.vaultMasterPassword = newPassword;
        state.vaultProtectionMode = 'master-password';
        state.vaultUnlocked = true;
        state.vaultHelloEnabled = false;
        state.emitVaultStatus();
        return { ok: true };
      },
      async helloStatus(): Promise<VaultHelloStatus> {
        return {
          available: true,
          enabled: state.vaultInitialized && state.vaultHelloEnabled,
          biometricType: 'windows-hello',
          clearOnLock: state.vaultHelloClearOnLock,
          ...(state.vaultInitialized ? {} : { unavailableReason: 'vault-uninitialized' as const }),
        };
      },
      async helloEnable(masterPassword?: string, clearOnLock?: boolean): Promise<VaultHelloStatus> {
        if (!state.vaultInitialized) {
          throw new Error('Vault is not initialized');
        }
        if (!state.vaultUnlocked) {
          if (!masterPassword || masterPassword !== state.vaultMasterPassword) {
            throw new Error('Invalid master password');
          }
          state.vaultUnlocked = true;
        }
        state.vaultHelloEnabled = true;
        state.vaultHelloClearOnLock = Boolean(clearOnLock);
        state.emitVaultStatus();
        return {
          available: true,
          enabled: true,
          biometricType: 'windows-hello',
          clearOnLock: state.vaultHelloClearOnLock,
        };
      },
      async helloDisable(): Promise<VaultHelloStatus> {
        state.vaultHelloEnabled = false;
        state.emitVaultStatus();
        return {
          available: true,
          enabled: false,
          biometricType: 'windows-hello',
          clearOnLock: state.vaultHelloClearOnLock,
        };
      },
      async unlockHello(): Promise<boolean> {
        if (!state.vaultInitialized || !state.vaultHelloEnabled) {
          return false;
        }
        state.vaultUnlocked = true;
        state.emitVaultStatus();
        return true;
      },
      async list(origin?: string): Promise<VaultEntrySummary[]> {
        if (!state.vaultUnlocked) return [];
        const rawOrigin = origin?.trim() ?? '';
        let filtered = state.vaultEntries;
        if (rawOrigin) {
          const targetHost = normalizeForgetfulDomain(rawOrigin);
          filtered = state.vaultEntries.filter((e) => {
            if (e.category === 'note') return false;
            if (e.origin === rawOrigin) return true;
            if (!targetHost) return false;
            const entryHost = normalizeForgetfulDomain(e.origin);
            return (
              entryHost === targetHost ||
              entryHost.endsWith(`.${targetHost}`) ||
              targetHost.endsWith(`.${entryHost}`)
            );
          });
        }
        return filtered.map(({ password: _p, totpSecret, ...rest }) => ({
          ...rest,
          hasTotp: Boolean(totpSecret),
        }));
      },
      async get(id: string) {
        if (!state.vaultUnlocked) return null;
        return state.vaultEntries.find((e) => e.id === id) ?? null;
      },
      async save(entry) {
        if (!state.vaultUnlocked) {
          throw new Error('Vault is locked');
        }
        const now = Date.now();
        if (entry.id) {
          const existing = state.vaultEntries.find((e) => e.id === entry.id);
          if (!existing) {
            throw new Error('Vault entry not found');
          }
          const category =
            entry.category !== undefined
              ? normalizeCategory(entry.category)
              : (existing.category ?? 'login');
          const favorite =
            entry.favorite !== undefined ? Boolean(entry.favorite) : existing.favorite;
          const tags = entry.tags !== undefined ? normalizeTags(entry.tags) : existing.tags;
          const updated: VaultEntry = {
            ...existing,
            ...entry,
            id: existing.id,
            category,
            ...(favorite !== undefined ? { favorite } : {}),
            ...(tags !== undefined ? { tags } : { tags: undefined }),
            createdAt: existing.createdAt,
            updatedAt: now,
            passwordUpdatedAt:
              entry.password !== existing.password
                ? now
                : (existing.passwordUpdatedAt ?? existing.updatedAt),
          };
          state.vaultEntries = state.vaultEntries.map((e) => (e.id === entry.id ? updated : e));
          state.emitVaultStatus();
          const { password: _p, totpSecret, ...summary } = updated;
          return { ...summary, hasTotp: Boolean(totpSecret) };
        }
        const category = normalizeCategory(entry.category);
        const tags = normalizeTags(entry.tags);
        const created: VaultEntry = {
          ...entry,
          id: state.nextId('v'),
          category,
          ...(entry.favorite !== undefined ? { favorite: Boolean(entry.favorite) } : {}),
          ...(tags ? { tags } : {}),
          createdAt: now,
          updatedAt: now,
          passwordUpdatedAt: now,
        };
        state.vaultEntries = [created, ...state.vaultEntries];
        state.emitVaultStatus();
        const { password: _p, totpSecret, ...summary } = created;
        return { ...summary, hasTotp: Boolean(totpSecret) };
      },
      async delete(id: string) {
        if (!state.vaultUnlocked) return false;
        const before = state.vaultEntries.length;
        state.vaultEntries = state.vaultEntries.filter((e) => e.id !== id);
        if (state.vaultEntries.length !== before) {
          state.emitVaultStatus();
        }
        return true;
      },
      async generatePassword(length = 20, options?: PasswordGenOptions) {
        return createPasswordString(length, options);
      },
      async fillGeneratedPassword(payload?: {
        tabId?: string;
        length?: number;
        options?: PasswordGenOptions;
      }): Promise<VaultFillGeneratedResult> {
        if (!state.vaultUnlocked) {
          return { ok: false, reason: 'vault-locked' };
        }
        const targetTab = state.tabs.find((t) => t.id === (payload?.tabId || state.activeTabId));
        if (!targetTab) {
          return { ok: false, reason: 'tab-not-found' };
        }
        if (
          targetTab.isPrivate ||
          (state.tunnelStatus.mode === 'tor' && state.tunnelConfig.torEphemeralPrivate)
        ) {
          return { ok: false, reason: 'disallowed-context' };
        }
        const password = createPasswordString(payload?.length, payload?.options);
        return { ok: true, password };
      },
      async importPasswords(content: string): Promise<VaultImportResult> {
        if (!state.vaultUnlocked) {
          return { ok: false, imported: 0, skipped: 0, total: 0, error: 'Vault is locked' };
        }
        try {
          const parsed = parseImportItems(content);
          const seen = new Set(state.vaultEntries.map((e) => entryDedupeKey(e)));
          const now = Date.now();
          let imported = 0;
          let skipped = 0;
          const added: VaultEntry[] = [];

          for (const item of parsed) {
            const key = entryDedupeKey(item);
            if (seen.has(key)) {
              skipped++;
              continue;
            }
            seen.add(key);
            added.push({
              id: state.nextId('v'),
              title: item.title,
              origin: item.origin,
              username: item.username,
              password: item.password,
              ...(item.notes !== undefined ? { notes: item.notes } : {}),
              ...(item.totpSecret !== undefined ? { totpSecret: item.totpSecret } : {}),
              ...(item.favorite ? { favorite: true } : {}),
              ...(item.tags ? { tags: item.tags } : {}),
              category: item.category,
              createdAt: now,
              updatedAt: now,
              passwordUpdatedAt: now,
            });
            imported++;
          }

          if (added.length > 0) {
            state.vaultEntries = [...added, ...state.vaultEntries];
            state.emitVaultStatus();
          }

          return {
            ok: true,
            imported,
            skipped,
            total: imported + skipped,
          };
        } catch (err) {
          return {
            ok: false,
            imported: 0,
            skipped: 0,
            total: 0,
            error: err instanceof Error ? err.message : 'Invalid import format',
          };
        }
      },
      async exportPasswords(format: 'csv' | 'json' = 'csv'): Promise<VaultExportResult> {
        if (!state.vaultUnlocked) {
          return { ok: false, error: 'Vault is locked' };
        }
        if (format === 'json') {
          const exported = state.vaultEntries.map((e) => ({
            id: e.id,
            title: e.title,
            origin: e.origin,
            username: e.username,
            password: e.password,
            ...(e.notes !== undefined ? { notes: e.notes } : {}),
            ...(e.totpSecret !== undefined ? { totpSecret: e.totpSecret } : {}),
            favorite: Boolean(e.favorite),
            tags: e.tags ?? [],
            category: e.category ?? 'login',
            createdAt: e.createdAt,
            updatedAt: e.updatedAt,
            passwordUpdatedAt: e.passwordUpdatedAt ?? e.updatedAt,
            ...(e.lastUsedAt !== undefined ? { lastUsedAt: e.lastUsedAt } : {}),
          }));
          return {
            ok: true,
            content: JSON.stringify(exported, null, 2),
            count: exported.length,
          };
        }

        const header = ['name', 'url', 'username', 'password', 'note', 'totp', 'favorite', 'tags', 'category'];
        const lines: string[] = [header.join(',')];
        for (const e of state.vaultEntries) {
          const cells = [
            e.title,
            e.origin,
            e.username,
            e.password,
            e.notes ?? '',
            e.totpSecret ?? '',
            e.favorite ? 'true' : 'false',
            (e.tags ?? []).join(';'),
            e.category ?? 'login',
          ];
          lines.push(cells.map(escapeCsvCell).join(','));
        }
        return {
          ok: true,
          content: lines.join('\r\n'),
          count: state.vaultEntries.length,
        };
      },
      async getTotp(id: string): Promise<TotpCode | null> {
        const found = state.vaultEntries.find((e) => e.id === id);
        if (!found?.totpSecret) return null;
        const period = 30;
        const remainingSecs = period - (Math.floor(Date.now() / 1000) % period);
        return { code: '000000', remainingSecs, period };
      },
      async commitPrompt(): Promise<VaultCommitPromptResult> {
        return { ok: true, action: 'saved' };
      },
      async dismissPrompt() {},
      async fillTab() {
        return { ok: true };
      },
      async getAutofillState(tabId?: string): Promise<VaultAutofillStatePayload> {
        const t = state.tabs.find((x) => x.id === (tabId ?? state.activeTabId));
        return {
          tabId: t?.id ?? null,
          origin: null,
          hasForm: false,
          locked: !state.vaultUnlocked,
          initialized: state.vaultInitialized,
          protectionMode: state.vaultProtectionMode,
          hasAnyEntries: state.vaultEntries.length > 0,
          entries: [],
        };
      },
      async getHealth(): Promise<VaultHealthReport> {
        if (!state.vaultUnlocked) {
          return {
            score: 100,
            totalEntries: 0,
            weakCount: 0,
            shortCount: 0,
            reusedCount: 0,
            oldCount: 0,
            missingTotpCount: 0,
            weakIds: [],
            shortIds: [],
            reusedIds: [],
            oldIds: [],
            totpEnabledCount: 0,
            issues: [],
          };
        }
        const loginEntries = state.vaultEntries.filter((e) => e.category !== 'note');
        const totpCount = loginEntries.filter((e) => Boolean(e.totpSecret)).length;
        const pwdCounts = new Map<string, number>();
        for (const e of loginEntries) {
          if (e.password) {
            pwdCounts.set(e.password, (pwdCounts.get(e.password) ?? 0) + 1);
          }
        }
        const now = Date.now();
        const oldCutoffMs = 180 * 24 * 60 * 60 * 1000;
        const weakIds: string[] = [];
        const shortIds: string[] = [];
        const reusedIds: string[] = [];
        const oldIds: string[] = [];
        const issues: VaultHealthIssue[] = [];

        for (const e of loginEntries) {
          const pwd = e.password ?? '';
          const classes =
            (/[a-z]/.test(pwd) ? 1 : 0) +
            (/[A-Z]/.test(pwd) ? 1 : 0) +
            (/[0-9]/.test(pwd) ? 1 : 0) +
            (/[^a-zA-Z0-9]/.test(pwd) ? 1 : 0);
          const isShort = pwd.length < 12;
          if (isShort) shortIds.push(e.id);
          const isWeak =
            pwd.length < 10 ||
            classes < 3 ||
            /^(password|123456|qwerty|admin|letmein)/i.test(pwd);
          if (isWeak) {
            weakIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'weak',
            });
          }
          if ((pwdCounts.get(pwd) ?? 0) > 1) {
            reusedIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'reused',
            });
          }
          const pwdTs = e.passwordUpdatedAt ?? e.updatedAt;
          if (now - pwdTs > oldCutoffMs) {
            oldIds.push(e.id);
            issues.push({
              entryId: e.id,
              title: e.title,
              origin: e.origin,
              username: e.username,
              issue: 'old',
            });
          }
        }

        const total = loginEntries.length;
        const shortCount = shortIds.length;
        const penalty =
          weakIds.length * 18 + shortCount * 8 + reusedIds.length * 14 + oldIds.length * 6;
        const score = total === 0 ? 100 : Math.max(0, Math.min(100, 100 - penalty));

        return {
          score,
          totalEntries: total,
          weakCount: weakIds.length,
          shortCount,
          reusedCount: reusedIds.length,
          oldCount: oldIds.length,
          missingTotpCount: Math.max(0, total - totpCount),
          weakIds,
          shortIds,
          reusedIds,
          oldIds,
          totpEnabledCount: totpCount,
          issues,
        };
      },
      async checkBreaches(): Promise<VaultBreachReport> {
        if (!state.vaultUnlocked) {
          return {
            checkedCount: 0,
            breachedEntries: [],
            checkedAt: Date.now(),
            error: 'Vault is locked',
          };
        }
        const commonExposed = new Map<string, number>([
          ['password', 9_800_000],
          ['123456', 24_000_000],
          ['12345678', 8_200_000],
          ['qwerty', 4_100_000],
          ['password123', 1_250_000],
          ['admin123', 640_000],
          ['letmein', 920_000],
        ]);
        const loginEntries = state.vaultEntries.filter((e) => e.category !== 'note');
        const breachedEntries: VaultBreachEntry[] = [];
        for (const entry of loginEntries) {
          const hit = commonExposed.get(entry.password.toLowerCase());
          if (hit) {
            breachedEntries.push({ id: entry.id, title: entry.title, count: hit });
          }
        }
        return {
          checkedCount: loginEntries.length,
          breachedEntries,
          checkedAt: Date.now(),
        };
      },
      async getCards(): Promise<VaultCardSummary[]> {
        if (!state.vaultUnlocked) return [];
        return state.summarizeCards();
      },
      async getCard(id: string): Promise<VaultCard | null> {
        if (!state.vaultUnlocked) return null;
        return state.vaultCards.find((c) => c.id === id) ?? null;
      },
      async saveCard(card: VaultCardInput): Promise<VaultCardSummary> {
        if (!state.vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const now = Date.now();
        const digits = (card.cardNumber ?? '').replace(/\D/g, '');
        const last4 = card.last4?.trim() || (digits.length >= 4 ? digits.slice(-4) : digits);
        const brand = card.brand?.trim() || detectCardBrand(card.cardNumber ?? '');
        const existing = card.id ? state.vaultCards.find((c) => c.id === card.id) : undefined;
        const saved: VaultCard = {
          id: existing?.id ?? state.nextId('card'),
          label: card.label ?? '',
          cardholderName: card.cardholderName ?? '',
          brand,
          last4,
          cardNumber: card.cardNumber ?? existing?.cardNumber ?? '',
          expMonth: Number(card.expMonth) || 1,
          expYear: Number(card.expYear) || 2028,
          cvc: card.cvc ?? existing?.cvc ?? '',
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        state.vaultCards = existing
          ? state.vaultCards.map((c) => (c.id === existing.id ? saved : c))
          : [saved, ...state.vaultCards];
        state.emitVaultCards();
        const { cardNumber: _n, cvc: _c, ...summary } = saved;
        return summary;
      },
      async deleteCard(id: string): Promise<boolean> {
        if (!state.vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const before = state.vaultCards.length;
        state.vaultCards = state.vaultCards.filter((c) => c.id !== id);
        const deleted = state.vaultCards.length < before;
        state.emitVaultCards();
        return deleted;
      },
      async getAddresses(): Promise<VaultAddress[]> {
        if (!state.vaultUnlocked) return [];
        return state.vaultAddresses.map((a) => ({ ...a }));
      },
      async saveAddress(address: VaultAddressInput): Promise<VaultAddress> {
        if (!state.vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const now = Date.now();
        const existing = address.id
          ? state.vaultAddresses.find((a) => a.id === address.id)
          : undefined;
        const saved: VaultAddress = {
          id: existing?.id ?? state.nextId('addr'),
          label: address.label ?? '',
          fullName: address.fullName ?? '',
          email: address.email ?? '',
          phone: address.phone ?? '',
          line1: address.line1 ?? '',
          line2: address.line2 ?? '',
          city: address.city ?? '',
          state: address.state ?? '',
          postalCode: address.postalCode ?? '',
          country: address.country ?? '',
          createdAt: existing?.createdAt ?? now,
          updatedAt: now,
        };
        state.vaultAddresses = existing
          ? state.vaultAddresses.map((a) => (a.id === existing.id ? saved : a))
          : [saved, ...state.vaultAddresses];
        state.emitVaultAddresses();
        return { ...saved };
      },
      async deleteAddress(id: string): Promise<boolean> {
        if (!state.vaultUnlocked) {
          throw new Error('Password vault is locked');
        }
        const before = state.vaultAddresses.length;
        state.vaultAddresses = state.vaultAddresses.filter((a) => a.id !== id);
        const deleted = state.vaultAddresses.length < before;
        state.emitVaultAddresses();
        return deleted;
      },
      async autofillInline(payload: {
        tabId?: string;
        kind: InlineAutofillKind;
        itemId?: string;
      }): Promise<InlineAutofillResult> {
        if (!state.vaultUnlocked) {
          return { ok: false, reason: 'vault-locked' };
        }
        const targetTab = state.tabs.find((t) => t.id === (payload.tabId || state.activeTabId));
        if (!targetTab) {
          return { ok: false, reason: 'tab-not-found' };
        }
        if (
          targetTab.isPrivate ||
          (state.tunnelStatus.mode === 'tor' && state.tunnelConfig.torEphemeralPrivate)
        ) {
          return { ok: false, reason: 'disallowed-context' };
        }
        return { ok: true, kind: payload.kind };
      },
      async passkeysList(_rpId?: string): Promise<VaultPasskeySummary[]> {
        return [];
      },
      async passkeysCreate(payload: {
        rpId: string;
        userName: string;
        userHandle?: string;
        algorithm: PasskeyAlgorithm;
      }): Promise<VaultPasskeySummary> {
        const now = Date.now();
        return {
          id: state.nextId('pk'),
          credentialId: state.nextId('cred'),
          rpId: payload.rpId,
          userName: payload.userName,
          userHandle: payload.userHandle ?? payload.userName,
          algorithm: payload.algorithm,
          signCount: 0,
          createdAt: now,
          publicKeyB64: '',
        };
      },
      async passkeysDelete(_id: string): Promise<boolean> {
        return false;
      },
      async sshList(_workspaceId?: string): Promise<VaultSshKeySummary[]> {
        return [];
      },
      async sshGenerate(payload: {
        label: string;
        algorithm: SshKeyAlgorithm;
        comment?: string;
        workspaceScope?: string;
      }): Promise<VaultSshKeySummary> {
        const now = Date.now();
        return {
          id: state.nextId('ssh'),
          label: payload.label,
          algorithm: payload.algorithm,
          publicKeyOpenssh: '',
          fingerprintSha256: '',
          comment: payload.comment ?? '',
          ...(payload.workspaceScope ? { workspaceScope: payload.workspaceScope } : {}),
          createdAt: now,
          updatedAt: now,
        };
      },
      async sshImport(payload: {
        label: string;
        privateKey: string;
        algorithm?: SshKeyAlgorithm;
        comment?: string;
        workspaceScope?: string;
      }): Promise<VaultSshKeySummary> {
        const now = Date.now();
        return {
          id: state.nextId('ssh'),
          label: payload.label,
          algorithm: payload.algorithm ?? 'ssh-ed25519',
          publicKeyOpenssh: '',
          fingerprintSha256: '',
          comment: payload.comment ?? '',
          ...(payload.workspaceScope ? { workspaceScope: payload.workspaceScope } : {}),
          createdAt: now,
          updatedAt: now,
        };
      },
      async sshDelete(_id: string): Promise<boolean> {
        return false;
      },
      async sshSign(payload: { id: string; message?: string; dataB64?: string }) {
        return {
          keyId: payload.id,
          algorithm: 'ssh-ed25519' as SshKeyAlgorithm,
          fingerprintSha256: '',
          signatureB64: '',
        };
      },
      async apiSecretsList(_workspaceId?: string): Promise<VaultApiSecretSummary[]> {
        return [];
      },
      async apiSecretsSave(payload: {
        workspaceId: string;
        name: string;
        service: string;
        envVarName?: string;
        value: string;
        notes?: string;
      }): Promise<VaultApiSecretSummary> {
        const now = Date.now();
        return {
          id: state.nextId('sec'),
          workspaceId: payload.workspaceId,
          name: payload.name,
          service: payload.service,
          ...(payload.envVarName ? { envVarName: payload.envVarName } : {}),
          createdAt: now,
          updatedAt: now,
        };
      },
      async apiSecretsGet(payload: { id: string; workspaceId: string }) {
        return { id: payload.id, workspaceId: payload.workspaceId, value: '' };
      },
      async apiSecretsExportEnv(workspaceId: string) {
        return { workspaceId, envText: '', count: 0 };
      },
      async apiSecretsDelete(_id: string): Promise<boolean> {
        return false;
      },
    },
  };
}
