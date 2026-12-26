import type { AetherAPI } from '@shared/ipc';
import type {
  PasswordGenOptions,
  TotpCode,
  VaultAutofillStatePayload,
  VaultBreachEntry,
  VaultBreachReport,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultExportResult,
  VaultFillGeneratedResult,
  VaultHealthIssue,
  VaultHealthReport,
  VaultImportResult,
} from '@shared/security-types';
import { normalizeForgetfulDomain, type PreviewFallbackState } from './state';
import {
  createPasswordString,
  entryDedupeKey,
  escapeCsvCell,
  normalizeCategory,
  normalizeTags,
  parseImportItems,
} from './vaultHelpers';

export type PreviewVaultEntryMethods = Pick<
  AetherAPI['vault'],
  | 'list'
  | 'get'
  | 'save'
  | 'delete'
  | 'generatePassword'
  | 'fillGeneratedPassword'
  | 'importPasswords'
  | 'exportPasswords'
  | 'getTotp'
  | 'commitPrompt'
  | 'dismissPrompt'
  | 'fillTab'
  | 'getAutofillState'
  | 'getHealth'
  | 'checkBreaches'
>;

export function createVaultEntryMethods(state: PreviewFallbackState): PreviewVaultEntryMethods {
  return {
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
      const nowSec = Math.floor(Date.now() / 1000);
      const counter = Math.floor(nowSec / period);
      const remainingSecs = period - (nowSec % period);
      const seed = `${found.totpSecret.trim().toUpperCase()}:${counter}`;
      let hash = 0x811c9dc5;
      for (let i = 0; i < seed.length; i += 1) {
        hash ^= seed.charCodeAt(i);
        hash = Math.imul(hash, 0x01000193) >>> 0;
      }
      const numeric = (hash % 999_999) + 1;
      return { code: numeric.toString().padStart(6, '0'), remainingSecs, period };
    },
    async commitPrompt(): Promise<VaultCommitPromptResult> {
      return { ok: true, action: 'saved' };
    },
    async dismissPrompt() {},
    async fillTab(tabId: string, entryId: string) {
      if (!state.vaultUnlocked || !entryId) return { ok: false };
      const tab = state.tabs.find((x) => x.id === (tabId || state.activeTabId));
      const entry = state.vaultEntries.find((e) => e.id === entryId);
      if (!tab || tab.isPrivate || !entry) return { ok: false };
      if (entry.origin && tab.url) {
        try {
          const tabOrigin = new URL(tab.url).origin;
          const entryOrigin = new URL(entry.origin).origin;
          if (tabOrigin === 'null' || entryOrigin === 'null' || tabOrigin !== entryOrigin) {
            return { ok: false };
          }
        } catch {
          return { ok: false };
        }
      }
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
  };
}
