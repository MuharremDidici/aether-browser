import type { AetherAPI } from '@shared/ipc';
import type { VaultPasskeySummary, VaultSshKeySummary } from '@shared/types';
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
  VaultHealthIssue,
  VaultHealthReport,
  VaultHelloStatus,
  VaultStatus,
} from '@shared/security-types';
import {
  detectCardBrand,
  normalizeForgetfulDomain,
  type PreviewFallbackState,
} from './state';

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
        state.vaultHelloEnabled = false;
        state.vaultHelloClearOnLock = false;
        state.emitVaultStatus();
        return true;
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
          const updated: VaultEntry = {
            ...existing,
            ...entry,
            id: existing.id,
            createdAt: existing.createdAt,
            updatedAt: now,
            passwordUpdatedAt:
              entry.password !== existing.password
                ? now
                : (existing.passwordUpdatedAt ?? existing.updatedAt),
          };
          state.vaultEntries = state.vaultEntries.map((e) => (e.id === entry.id ? updated : e));
          const { password: _p, totpSecret, ...summary } = updated;
          return { ...summary, hasTotp: Boolean(totpSecret) };
        }
        const created: VaultEntry = {
          ...entry,
          id: state.nextId('v'),
          createdAt: now,
          updatedAt: now,
          passwordUpdatedAt: now,
        };
        state.vaultEntries = [created, ...state.vaultEntries];
        const { password: _p, totpSecret, ...summary } = created;
        return { ...summary, hasTotp: Boolean(totpSecret) };
      },
      async delete(id: string) {
        if (!state.vaultUnlocked) return false;
        state.vaultEntries = state.vaultEntries.filter((e) => e.id !== id);
        return true;
      },
      async generatePassword(length = 20, options?: PasswordGenOptions) {
        const lower = options?.lowercase === false ? '' : 'abcdefghijkmnopqrstuvwxyz';
        const upper = options?.uppercase === false ? '' : 'ABCDEFGHJKLMNPQRSTUVWXYZ';
        const nums = options?.numbers === false ? '' : '23456789';
        const syms = options?.symbols === false ? '' : '!@#$%^&*()-_=+[]{}';
        const pool = lower + upper + nums + syms || 'abcdefghijkmnopqrstuvwxyz';
        let out = '';
        const arr = new Uint32Array(length);
        crypto.getRandomValues(arr);
        for (let i = 0; i < length; i++) {
          out += pool[(arr[i] ?? 0) % pool.length] ?? 'a';
        }
        return out;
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
        const totpCount = state.vaultEntries.filter((e) => Boolean(e.totpSecret)).length;
        const pwdCounts = new Map<string, number>();
        for (const e of state.vaultEntries) {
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

        for (const e of state.vaultEntries) {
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

        const total = state.vaultEntries.length;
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
        const breachedEntries: VaultBreachEntry[] = [];
        for (const entry of state.vaultEntries) {
          const hit = commonExposed.get(entry.password.toLowerCase());
          if (hit) {
            breachedEntries.push({ id: entry.id, title: entry.title, count: hit });
          }
        }
        return {
          checkedCount: state.vaultEntries.length,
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
      async sshList(_workspaceId?: string): Promise<VaultSshKeySummary[]> {
        return [];
      },
    },
  };
}
