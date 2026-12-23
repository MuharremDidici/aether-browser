import { IPC_INVOKE, type AetherAPI } from '@shared/ipc';
import { isBoolean, isRecord } from '@shared/ipcValidation';
import type {
  BounceTrackerStatus,
  ByocProvider,
  FilterListInfo,
  FilterListsStatus,
  PasskeyAlgorithm,
  SshKeyAlgorithm,
  SyncPairingResult,
  SyncTier,
  VaultApiSecretSummary,
  VaultPasskeySummary,
  VaultSshKeySummary,
  WorkspaceTunnelLane,
} from '@shared/types';
import type {
  ClearBrowsingDataOptions,
  FolderPickResult,
  ForgetfulDomainToggleResult,
  InlineAutofillKind,
  InlineAutofillResult,
  PasswordGenOptions,
  PermissionDecision,
  PermissionPromptResponsePayload,
  PermissionType,
  SecurityAuditSummary,
  ShieldConfig,
  ShieldStats,
  SitePermissionRecord,
  SiteSecurityInfo,
  SiteShieldOverride,
  SyncConfigPatch,
  SyncOperationResult,
  SyncSetupResult,
  SyncStatus,
  TotpCode,
  TunnelConfig,
  TunnelMode,
  TunnelStatus,
  TunnelTestResult,
  VaultAddress,
  VaultAddressInput,
  VaultAutofillStatePayload,
  VaultBreachReport,
  VaultCard,
  VaultCardInput,
  VaultCardSummary,
  VaultCommitPromptResult,
  VaultEntry,
  VaultEntrySummary,
  VaultExportResult,
  VaultFillGeneratedResult,
  VaultHealthReport,
  VaultHelloStatus,
  VaultImportResult,
  VaultModeActionResult,
  VaultSetupModePayload,
  VaultStatus,
  VaultSwitchModePayload,
} from '@shared/security-types';
import {
  logTransportDebug,
  normalizeOkResult,
  preserveAetherChromeLocalStorage,
  rangeToMs,
  type NativeInvokeFn,
} from './core';

export type NativeSecurityDomain = Required<
  Pick<AetherAPI, 'security' | 'vault' | 'tunnel' | 'sync' | 'clipboard'>
>;

export function createNativeSecurityDomain(invoke: NativeInvokeFn): NativeSecurityDomain {
  const clipboardApi: NonNullable<AetherAPI['clipboard']> = {
    writeSensitive: async (text: string): Promise<boolean> => {
      if (!text) return false;
      try {
        const raw = await invoke<{ ok?: unknown } | boolean>(
          IPC_INVOKE.CLIPBOARD_WRITE_SENSITIVE,
          text
        );
        if (isBoolean(raw)) return raw;
        return isRecord(raw) ? Boolean(raw.ok) : false;
      } catch (err) {
        logTransportDebug('clipboard.writeSensitive', err);
        return false;
      }
    },
    clearIfMatches: async (expected: string): Promise<boolean> => {
      if (!expected) return false;
      try {
        const raw = await invoke<{ cleared?: unknown } | boolean>(
          IPC_INVOKE.CLIPBOARD_CLEAR_IF_MATCHES,
          expected
        );
        if (isBoolean(raw)) return raw;
        return isRecord(raw) ? Boolean(raw.cleared) : false;
      } catch (err) {
        logTransportDebug('clipboard.clearIfMatches', err);
        return false;
      }
    },
  };

  return {
    clipboard: clipboardApi,
    security: {
      getShieldConfig: () => invoke<ShieldConfig>(IPC_INVOKE.SECURITY_GET_SHIELD_CONFIG),
      updateShieldConfig: (patch: Partial<ShieldConfig>) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_UPDATE_SHIELD_CONFIG, patch),
      setSiteOverride: (host: string, override: Partial<SiteShieldOverride> | null) =>
        invoke<ShieldConfig>(IPC_INVOKE.SECURITY_SET_SITE_OVERRIDE, host, override),
      toggleWhitelist: (origin: string) =>
        invoke<boolean>(IPC_INVOKE.SECURITY_TOGGLE_WHITELIST, origin),
      toggleForgetfulDomain: (domain: string) =>
        invoke<ForgetfulDomainToggleResult>(IPC_INVOKE.SECURITY_TOGGLE_FORGETFUL_DOMAIN, domain),
      getShieldStats: () => invoke<ShieldStats>(IPC_INVOKE.SECURITY_GET_SHIELD_STATS),
      resetShieldStats: () => invoke<void>(IPC_INVOKE.SECURITY_RESET_SHIELD_STATS),
      getBounceStatus: () => invoke<BounceTrackerStatus>(IPC_INVOKE.SECURITY_GET_BOUNCE_STATUS),
      purgeBounceTrackers: (minAgeMs?: number) =>
        invoke<{ purged: string[]; count: number; status: BounceTrackerStatus }>(
          IPC_INVOKE.SECURITY_PURGE_BOUNCE_TRACKERS,
          minAgeMs !== undefined ? { minAgeMs } : {}
        ),
      addBounceProtectedOrigin: (origin: string) =>
        invoke<BounceTrackerStatus>(IPC_INVOKE.SECURITY_ADD_BOUNCE_PROTECTED_ORIGIN, { origin }),
      removeBounceProtectedOrigin: (origin: string) =>
        invoke<{ removed: boolean; status: BounceTrackerStatus }>(
          IPC_INVOKE.SECURITY_REMOVE_BOUNCE_PROTECTED_ORIGIN,
          { origin }
        ),
      getSiteInfo: (url: string, tabId?: string) =>
        invoke<SiteSecurityInfo>(IPC_INVOKE.SECURITY_GET_SITE_INFO, url, tabId),
      getPermissions: (origin?: string) =>
        invoke<SitePermissionRecord[]>(IPC_INVOKE.SECURITY_GET_PERMISSIONS, origin),
      setPermission: (
        origin: string,
        permission: PermissionType,
        decision: PermissionDecision
      ) => invoke<void>(IPC_INVOKE.SECURITY_SET_PERMISSION, origin, permission, decision),
      respondPermissionPrompt: async (payload: PermissionPromptResponsePayload) => {
        const raw = await invoke<unknown>(IPC_INVOKE.SECURITY_RESPOND_PERMISSION_PROMPT, payload);
        return normalizeOkResult(raw);
      },
      clearPermissions: (origin?: string) =>
        invoke<void>(IPC_INVOKE.SECURITY_CLEAR_PERMISSIONS, origin),
      allowCertBypass: async (originUrl: string) =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.SECURITY_ALLOW_CERT_BYPASS, originUrl)),
      clearBrowsingData: async (options: ClearBrowsingDataOptions) => {
        const normalized: ClearBrowsingDataOptions = {
          ...options,
          localStorage: options.localStorage ?? options.storage ?? false,
          rangeMs: options.rangeMs !== undefined ? options.rangeMs : rangeToMs(options.range),
        };
        const clearsLocalStorage = Boolean(normalized.localStorage || normalized.storage);
        if (clearsLocalStorage) {
          await preserveAetherChromeLocalStorage(() =>
            invoke<unknown>(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA, normalized)
          );
          return;
        }
        await invoke<unknown>(IPC_INVOKE.PRIVACY_CLEAR_BROWSING_DATA, normalized);
      },
      clearSiteData: async (origin: string, partition?: string) => {
        await invoke<unknown>(IPC_INVOKE.SECURITY_CLEAR_SITE_DATA, origin, partition);
      },
      panicBurn: async () => {
        const raw = await invoke<unknown>(IPC_INVOKE.SECURITY_PANIC_BURN);
        return normalizeOkResult(raw);
      },
      getAudit: () => invoke<SecurityAuditSummary>(IPC_INVOKE.SECURITY_GET_AUDIT),
      getFilterLists: async () => {
        try {
          const res = await invoke<FilterListsStatus>(IPC_INVOKE.SHIELD_GET_FILTER_LISTS);
          if (isRecord(res) && Array.isArray(res.lists)) return res;
        } catch (err) {
          logTransportDebug('security.getFilterLists', err);
        }
        return { totalRules: 0, lists: [] };
      },
      updateFilterLists: () =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_UPDATE_FILTER_LISTS
        ),
      setFilterListEnabled: (id: string, enabled: boolean) =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_SET_FILTER_LIST_ENABLED,
          id,
          enabled
        ),
      addCustomFilterUrl: (url: string) =>
        invoke<{ ok?: boolean; id?: string; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_ADD_CUSTOM_FILTER_URL,
          url
        ),
      removeCustomFilterUrl: (url: string) =>
        invoke<{ ok?: boolean; totalRules?: number; lists?: FilterListInfo[] }>(
          IPC_INVOKE.SHIELD_REMOVE_CUSTOM_FILTER_URL,
          url
        ),
    },
    vault: {
      getStatus: () => invoke<VaultStatus>(IPC_INVOKE.VAULT_GET_STATUS),
      setup: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_SETUP, masterPassword),
      setupMode: (payload: VaultSetupModePayload) =>
        invoke<VaultModeActionResult>(IPC_INVOKE.VAULT_SETUP_MODE, payload),
      switchMode: (payload: VaultSwitchModePayload) =>
        invoke<VaultModeActionResult>(IPC_INVOKE.VAULT_SWITCH_MODE, payload),
      unlock: (masterPassword: string) => invoke<boolean>(IPC_INVOKE.VAULT_UNLOCK, masterPassword),
      unlockDevice: (recoveryKey?: string) =>
        invoke<boolean>(
          IPC_INVOKE.VAULT_UNLOCK_DEVICE,
          ...(recoveryKey !== undefined ? [recoveryKey] : [])
        ),
      lock: () => invoke<void>(IPC_INVOKE.VAULT_LOCK),
      setAutoLock: (minutes: number) =>
        invoke<VaultStatus>(IPC_INVOKE.VAULT_SET_AUTO_LOCK, minutes),
      changeMasterPassword: (currentPassword: string, newPassword: string) =>
        invoke<{ ok: boolean; error?: string }>(
          IPC_INVOKE.VAULT_CHANGE_MASTER_PASSWORD,
          currentPassword,
          newPassword
        ),
      list: (origin?: string) => invoke<VaultEntrySummary[]>(IPC_INVOKE.VAULT_LIST, origin),
      get: (id: string) => invoke<VaultEntry | null>(IPC_INVOKE.VAULT_GET, id),
      save: (entry: Omit<VaultEntry, 'id' | 'createdAt' | 'updatedAt'> & { id?: string }) =>
        invoke<VaultEntrySummary>(IPC_INVOKE.VAULT_SAVE, entry),
      delete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE, id),
      generatePassword: (length?: number, options?: PasswordGenOptions) =>
        invoke<string>(IPC_INVOKE.VAULT_GENERATE_PASSWORD, length, options),
      fillGeneratedPassword: (payload?: {
        tabId?: string;
        length?: number;
        options?: PasswordGenOptions;
      }) => invoke<VaultFillGeneratedResult>(IPC_INVOKE.VAULT_FILL_GENERATED, payload ?? {}),
      importPasswords: (content: string) =>
        invoke<VaultImportResult>(IPC_INVOKE.VAULT_IMPORT_PASSWORDS, content),
      exportPasswords: (format?: 'csv' | 'json') =>
        invoke<VaultExportResult>(
          IPC_INVOKE.VAULT_EXPORT_PASSWORDS,
          ...(format !== undefined ? [format] : [])
        ),
      getTotp: (id: string) => invoke<TotpCode | null>(IPC_INVOKE.VAULT_TOTP, id),
      getHealth: () => invoke<VaultHealthReport>(IPC_INVOKE.VAULT_HEALTH),
      checkBreaches: () => invoke<VaultBreachReport>(IPC_INVOKE.VAULT_CHECK_BREACHES),
      commitPrompt: (promptId: string, username?: string, title?: string) =>
        invoke<VaultCommitPromptResult>(
          IPC_INVOKE.VAULT_COMMIT_PROMPT,
          promptId,
          username,
          title
        ),
      dismissPrompt: () => invoke<void>(IPC_INVOKE.VAULT_DISMISS_PROMPT),
      fillTab: (tabId: string, entryId: string) =>
        invoke<{ ok: boolean }>(IPC_INVOKE.VAULT_FILL_TAB, tabId, entryId),
      getAutofillState: (tabId?: string) =>
        invoke<VaultAutofillStatePayload>(IPC_INVOKE.VAULT_AUTOFILL_STATE, tabId),
      helloStatus: () => invoke<VaultHelloStatus>(IPC_INVOKE.VAULT_HELLO_STATUS),
      helloEnable: (masterPassword?: string, clearOnLock?: boolean) =>
        invoke<VaultHelloStatus>(
          IPC_INVOKE.VAULT_HELLO_ENABLE,
          ...(clearOnLock !== undefined
            ? [masterPassword ?? '', clearOnLock]
            : masterPassword !== undefined
              ? [masterPassword]
              : [])
        ),
      helloDisable: () => invoke<VaultHelloStatus>(IPC_INVOKE.VAULT_HELLO_DISABLE),
      unlockHello: () => invoke<boolean>(IPC_INVOKE.VAULT_UNLOCK_HELLO),
      getCards: () => invoke<VaultCardSummary[]>(IPC_INVOKE.VAULT_GET_CARDS),
      getCard: (id: string) => invoke<VaultCard | null>(IPC_INVOKE.VAULT_GET_CARD, id),
      saveCard: (card: VaultCardInput) => invoke<VaultCardSummary>(IPC_INVOKE.VAULT_SAVE_CARD, card),
      deleteCard: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE_CARD, id),
      getAddresses: () => invoke<VaultAddress[]>(IPC_INVOKE.VAULT_GET_ADDRESSES),
      saveAddress: (address: VaultAddressInput) =>
        invoke<VaultAddress>(IPC_INVOKE.VAULT_SAVE_ADDRESS, address),
      deleteAddress: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_DELETE_ADDRESS, id),
      autofillInline: (payload: { tabId?: string; kind: InlineAutofillKind; itemId?: string }) =>
        invoke<InlineAutofillResult>(IPC_INVOKE.VAULT_AUTOFILL_INLINE, payload),
      passkeysList: (rpId?: string) =>
        invoke<VaultPasskeySummary[]>(
          IPC_INVOKE.VAULT_PASSKEYS_LIST,
          ...(rpId !== undefined ? [{ rpId }] : [])
        ),
      passkeysCreate: (payload: {
        rpId: string;
        userName: string;
        userHandle?: string;
        algorithm: PasskeyAlgorithm;
      }) => invoke<VaultPasskeySummary>(IPC_INVOKE.VAULT_PASSKEYS_CREATE, payload),
      passkeysDelete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_PASSKEYS_DELETE, id),
      sshList: (workspaceId?: string) =>
        invoke<VaultSshKeySummary[]>(
          IPC_INVOKE.VAULT_SSH_LIST,
          ...(workspaceId !== undefined ? [{ workspaceId }] : [])
        ),
      sshGenerate: (payload: {
        label: string;
        algorithm: SshKeyAlgorithm;
        comment?: string;
        workspaceScope?: string;
      }) => invoke<VaultSshKeySummary>(IPC_INVOKE.VAULT_SSH_GENERATE, payload),
      sshImport: (payload: {
        label: string;
        privateKey: string;
        algorithm?: SshKeyAlgorithm;
        comment?: string;
        workspaceScope?: string;
      }) => invoke<VaultSshKeySummary>(IPC_INVOKE.VAULT_SSH_IMPORT, payload),
      sshDelete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_SSH_DELETE, id),
      sshSign: (payload: { id: string; message?: string; dataB64?: string }) =>
        invoke<{
          keyId: string;
          algorithm: SshKeyAlgorithm;
          fingerprintSha256: string;
          signatureB64: string;
        }>(IPC_INVOKE.VAULT_SSH_SIGN, payload),
      apiSecretsList: (workspaceId?: string) =>
        invoke<VaultApiSecretSummary[]>(
          IPC_INVOKE.VAULT_API_SECRETS_LIST,
          ...(workspaceId !== undefined ? [{ workspaceId }] : [])
        ),
      apiSecretsSave: (payload: {
        workspaceId: string;
        name: string;
        service: string;
        envVarName?: string;
        value: string;
        notes?: string;
      }) => invoke<VaultApiSecretSummary>(IPC_INVOKE.VAULT_API_SECRETS_SAVE, payload),
      apiSecretsGet: (payload: { id: string; workspaceId: string }) =>
        invoke<{ id: string; workspaceId: string; value: string }>(
          IPC_INVOKE.VAULT_API_SECRETS_GET,
          payload
        ),
      apiSecretsExportEnv: (workspaceId: string) =>
        invoke<{ workspaceId: string; envText: string; count: number }>(
          IPC_INVOKE.VAULT_API_SECRETS_EXPORT_ENV,
          { workspaceId }
        ),
      apiSecretsDelete: (id: string) => invoke<boolean>(IPC_INVOKE.VAULT_API_SECRETS_DELETE, id),
    },
    tunnel: {
      getStatus: () => invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_GET_STATUS),
      getConfig: () => invoke<TunnelConfig>(IPC_INVOKE.TUNNEL_GET_CONFIG),
      setMode: (mode: TunnelMode) => invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_SET_MODE, mode),
      updateConfig: (patch: Partial<TunnelConfig>) =>
        invoke<TunnelStatus>(IPC_INVOKE.TUNNEL_UPDATE_CONFIG, patch),
      newTorCircuit: async () =>
        normalizeOkResult(await invoke<unknown>(IPC_INVOKE.TUNNEL_NEW_TOR_CIRCUIT)),
      testConnection: () => invoke<TunnelTestResult>(IPC_INVOKE.TUNNEL_TEST_CONNECTION),
      getWorkspaceLanes: () => invoke<WorkspaceTunnelLane[]>(IPC_INVOKE.TUNNEL_GET_WORKSPACE_LANES),
      setWorkspaceLane: (policy: WorkspaceTunnelLane) =>
        invoke<WorkspaceTunnelLane>(IPC_INVOKE.TUNNEL_SET_WORKSPACE_LANE, policy),
      removeWorkspaceLane: (workspaceId: string) =>
        invoke<{ ok: boolean; workspaceId: string }>(IPC_INVOKE.TUNNEL_REMOVE_WORKSPACE_LANE, {
          workspaceId,
        }),
    },
    sync: {
      getStatus: () => invoke<SyncStatus>(IPC_INVOKE.SYNC_GET_STATUS),
      setupKey: (passphraseOrSecret: string, isRecoverySecret = false) =>
        invoke<SyncSetupResult>(IPC_INVOKE.SYNC_SETUP_KEY, passphraseOrSecret, isRecoverySecret),
      configure: (config: SyncConfigPatch) => invoke<SyncStatus>(IPC_INVOKE.SYNC_CONFIGURE, config),
      exportBundle: (filePath: string, passphrase?: string) =>
        invoke<SyncOperationResult>(
          IPC_INVOKE.SYNC_EXPORT_BUNDLE,
          filePath,
          ...(passphrase !== undefined ? [passphrase] : [])
        ),
      importBundle: (filePath: string, passphrase?: string) =>
        invoke<SyncOperationResult>(
          IPC_INVOKE.SYNC_IMPORT_BUNDLE,
          filePath,
          ...(passphrase !== undefined ? [passphrase] : [])
        ),
      runNow: () => invoke<SyncOperationResult>(IPC_INVOKE.SYNC_RUN_NOW),
      disconnect: (wipeLocalState = false) =>
        invoke<SyncStatus>(IPC_INVOKE.SYNC_DISCONNECT, wipeLocalState),
      createPairing: (opts?: {
        relayUrl?: string;
        allowLoopbackHttp?: boolean;
        ttlSecs?: number;
      }) =>
        invoke<SyncPairingResult>(
          IPC_INVOKE.SYNC_CREATE_PAIRING,
          ...(opts ? [opts] : [])
        ),
      joinPairing: (
        codeOrOpts:
          | string
          | { code: string; roomId?: string; relayUrl?: string; allowLoopbackHttp?: boolean }
      ) => invoke<SyncOperationResult>(IPC_INVOKE.SYNC_JOIN_PAIRING, codeOrOpts),
      setTier: (
        tier: SyncTier,
        config?: {
          byocProvider?: ByocProvider;
          byocPath?: string;
          endpointUrl?: string;
          relayUrl?: string | null;
          relayAllowLoopbackHttp?: boolean;
          webdavUrl?: string | null;
          webdavUsername?: string | null;
          webdavPassword?: string | null;
          webdavToken?: string | null;
        }
      ) => invoke<SyncStatus>(IPC_INVOKE.SYNC_SET_TIER, { tier, ...(config ?? {}) }),
      sendTab: (payload: {
        url: string;
        title?: string;
        targetDeviceId?: string;
        targetWorkspaceId?: string;
      }) =>
        invoke<{
          ok: boolean;
          id?: string;
          seq?: number;
          namespaceId?: string;
          createdAtMs?: number;
          error?: string;
        }>(IPC_INVOKE.SYNC_SEND_TAB, payload),
      pollSentTabs: (opts?: { sinceSeq?: number; consume?: boolean; openInTabs?: boolean }) =>
        invoke<{
          ok: boolean;
          headSeq?: number;
          lastSeq?: number;
          items: Array<{
            id: string;
            url: string;
            title: string;
            senderDeviceId: string;
            targetDeviceId?: string | null;
            targetWorkspaceId?: string | null;
            sentAtMs: number;
          }>;
          error?: string;
        }>(IPC_INVOKE.SYNC_POLL_SENT_TABS, opts ?? {}),
      byocPickFolder: (initialDir?: string) =>
        invoke<FolderPickResult>(
          IPC_INVOKE.SYNC_BYOC_PICK_FOLDER,
          initialDir ? { initialDir } : {}
        ),
      byocSyncNow: (folderPath?: string) =>
        invoke<
          SyncOperationResult & {
            deltasPulled?: number;
            deltaPushed?: string | null;
            checkpointApplied?: string | null;
          }
        >(IPC_INVOKE.SYNC_BYOC_SYNC_NOW, folderPath ? { folderPath } : {}),
    },
  };
}
