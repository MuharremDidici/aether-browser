import type { AetherAPI } from '@shared/ipc';
import type {
  VaultHelloStatus,
  VaultModeActionResult,
  VaultSetupModePayload,
  VaultStatus,
  VaultSwitchModePayload,
} from '@shared/security-types';
import type { PreviewFallbackState } from './state';
import { generatePreviewRecoveryKey, normalizeRecoveryKey } from './vaultHelpers';

export type PreviewVaultAuthMethods = Pick<
  AetherAPI['vault'],
  | 'getStatus'
  | 'setup'
  | 'setupMode'
  | 'switchMode'
  | 'unlock'
  | 'unlockDevice'
  | 'lock'
  | 'setAutoLock'
  | 'changeMasterPassword'
  | 'helloStatus'
  | 'helloEnable'
  | 'helloDisable'
  | 'unlockHello'
>;

export function createVaultAuthMethods(state: PreviewFallbackState): PreviewVaultAuthMethods {
  return {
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
  };
}
