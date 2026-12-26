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
  VaultAddress,
  VaultAddressInput,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
} from '@shared/security-types';
import { detectCardBrand, type PreviewFallbackState } from './state';

export type PreviewVaultItemMethods = Pick<
  AetherAPI['vault'],
  | 'getCards'
  | 'getCard'
  | 'saveCard'
  | 'deleteCard'
  | 'getAddresses'
  | 'saveAddress'
  | 'deleteAddress'
  | 'autofillInline'
  | 'passkeysList'
  | 'passkeysCreate'
  | 'passkeysDelete'
  | 'sshList'
  | 'sshGenerate'
  | 'sshImport'
  | 'sshDelete'
  | 'sshSign'
  | 'apiSecretsList'
  | 'apiSecretsSave'
  | 'apiSecretsGet'
  | 'apiSecretsExportEnv'
  | 'apiSecretsDelete'
>;

export function createVaultItemMethods(state: PreviewFallbackState): PreviewVaultItemMethods {
  return {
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
    async passkeysList(rpId?: string): Promise<VaultPasskeySummary[]> {
      if (!state.vaultUnlocked) return [];
      const filter = rpId?.trim().toLowerCase() ?? '';
      const list = Array.from(state.vaultPasskeys.values());
      return filter
        ? list.filter((p) => p.rpId.toLowerCase() === filter || p.rpId.toLowerCase().endsWith(`.${filter}`))
        : list.map((p) => ({ ...p }));
    },
    async passkeysCreate(payload: {
      rpId: string;
      userName: string;
      userHandle?: string;
      algorithm: PasskeyAlgorithm;
    }): Promise<VaultPasskeySummary> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const now = Date.now();
      const id = state.nextId('pk');
      const created: VaultPasskeySummary = {
        id,
        credentialId: state.nextId('cred'),
        rpId: payload.rpId.trim(),
        userName: payload.userName.trim(),
        userHandle: payload.userHandle?.trim() || payload.userName.trim(),
        algorithm: payload.algorithm,
        signCount: 0,
        createdAt: now,
        publicKeyB64: btoa(`preview-pk:${id}:${payload.algorithm}`),
      };
      state.vaultPasskeys.set(id, created);
      state.emitVaultStatus();
      return { ...created };
    },
    async passkeysDelete(id: string): Promise<boolean> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const deleted = state.vaultPasskeys.delete(id);
      if (deleted) state.emitVaultStatus();
      return deleted;
    },
    async sshList(workspaceId?: string): Promise<VaultSshKeySummary[]> {
      if (!state.vaultUnlocked) return [];
      const filter = workspaceId?.trim() ?? '';
      return Array.from(state.vaultSshKeys.values())
        .filter((k) => !filter || !k.workspaceScope || k.workspaceScope === filter)
        .map(({ privateKey: _priv, ...summary }) => ({ ...summary }));
    },
    async sshGenerate(payload: {
      label: string;
      algorithm: SshKeyAlgorithm;
      comment?: string;
      workspaceScope?: string;
    }): Promise<VaultSshKeySummary> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const now = Date.now();
      const id = state.nextId('ssh');
      const pubBody = btoa(`${payload.algorithm}:${id}:${payload.label}`).slice(0, 48);
      const fingerprintSha256 = `SHA256:${btoa(`${id}:${now}`).replace(/=+$/, '').slice(0, 32)}`;
      const stored = {
        id,
        label: payload.label.trim(),
        algorithm: payload.algorithm,
        publicKeyOpenssh: `${payload.algorithm} ${pubBody} ${payload.comment ?? ''}`.trim(),
        fingerprintSha256,
        comment: payload.comment ?? '',
        ...(payload.workspaceScope ? { workspaceScope: payload.workspaceScope } : {}),
        createdAt: now,
        updatedAt: now,
        privateKey: `preview-private-${id}`,
      };
      state.vaultSshKeys.set(id, stored);
      const { privateKey: _priv, ...summary } = stored;
      return { ...summary };
    },
    async sshImport(payload: {
      label: string;
      privateKey: string;
      algorithm?: SshKeyAlgorithm;
      comment?: string;
      workspaceScope?: string;
    }): Promise<VaultSshKeySummary> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const now = Date.now();
      const id = state.nextId('ssh');
      const algorithm = payload.algorithm ?? 'ssh-ed25519';
      const pubBody = btoa(`${algorithm}:imp:${id}:${payload.privateKey.length}`).slice(0, 48);
      const fingerprintSha256 = `SHA256:${btoa(`imp:${id}:${payload.label}`).replace(/=+$/, '').slice(0, 32)}`;
      const stored = {
        id,
        label: payload.label.trim(),
        algorithm,
        publicKeyOpenssh: `${algorithm} ${pubBody} ${payload.comment ?? ''}`.trim(),
        fingerprintSha256,
        comment: payload.comment ?? '',
        ...(payload.workspaceScope ? { workspaceScope: payload.workspaceScope } : {}),
        createdAt: now,
        updatedAt: now,
        privateKey: payload.privateKey,
      };
      state.vaultSshKeys.set(id, stored);
      const { privateKey: _priv, ...summary } = stored;
      return { ...summary };
    },
    async sshDelete(id: string): Promise<boolean> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      return state.vaultSshKeys.delete(id);
    },
    async sshSign(payload: { id: string; message?: string; dataB64?: string }) {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const found = state.vaultSshKeys.get(payload.id);
      if (!found) {
        throw new Error(`SSH key not found: ${payload.id}`);
      }
      const now = Date.now();
      found.lastUsedAt = now;
      const msg = payload.dataB64 ?? payload.message ?? '';
      return {
        keyId: found.id,
        algorithm: found.algorithm,
        fingerprintSha256: found.fingerprintSha256,
        signatureB64: btoa(`sig:${found.id}:${msg.slice(0, 24)}`),
      };
    },
    async apiSecretsList(workspaceId?: string): Promise<VaultApiSecretSummary[]> {
      if (!state.vaultUnlocked) return [];
      const filter = workspaceId?.trim() ?? '';
      return Array.from(state.vaultApiSecrets.values())
        .filter((s) => !filter || s.workspaceId === filter)
        .map(({ value: _v, notes: _n, ...summary }) => ({ ...summary }));
    },
    async apiSecretsSave(payload: {
      workspaceId: string;
      name: string;
      service: string;
      envVarName?: string;
      value: string;
      notes?: string;
    }): Promise<VaultApiSecretSummary> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const now = Date.now();
      const existing = Array.from(state.vaultApiSecrets.values()).find(
        (s) => s.workspaceId === payload.workspaceId && s.name === payload.name
      );
      const id = existing?.id ?? state.nextId('sec');
      const stored = {
        id,
        workspaceId: payload.workspaceId,
        name: payload.name.trim(),
        service: payload.service.trim(),
        ...(payload.envVarName ? { envVarName: payload.envVarName.trim() } : {}),
        value: payload.value,
        ...(payload.notes !== undefined ? { notes: payload.notes } : {}),
        createdAt: existing?.createdAt ?? now,
        updatedAt: now,
      };
      state.vaultApiSecrets.set(id, stored);
      const { value: _v, notes: _n, ...summary } = stored;
      return { ...summary };
    },
    async apiSecretsGet(payload: { id: string; workspaceId: string }) {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const found = state.vaultApiSecrets.get(payload.id);
      if (!found || found.workspaceId !== payload.workspaceId) {
        throw new Error(`API secret not found: ${payload.id}`);
      }
      found.lastUsedAt = Date.now();
      return { id: found.id, workspaceId: found.workspaceId, value: found.value };
    },
    async apiSecretsExportEnv(workspaceId: string) {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      const items = Array.from(state.vaultApiSecrets.values()).filter(
        (s) => s.workspaceId === workspaceId
      );
      const lines = items.map((s) => {
        const key = (s.envVarName || s.name).toUpperCase().replace(/[^A-Z0-9_]/g, '_');
        return `${key}=${JSON.stringify(s.value)}`;
      });
      return { workspaceId, envText: lines.join('\n'), count: items.length };
    },
    async apiSecretsDelete(id: string): Promise<boolean> {
      if (!state.vaultUnlocked) {
        throw new Error('Password vault is locked');
      }
      return state.vaultApiSecrets.delete(id);
    },
  };
}
