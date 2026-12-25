import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type {
  VaultHelloStatus,
  VaultModeActionResult,
  VaultSetupModePayload,
  VaultStatus,
} from '@shared/security-types';
import { flushClipboardAutoClear } from '../../../utils/clipboard';
import { logIgnoredError } from '../../../utils/logIgnoredError';
import { normalizeTimestampMs } from '../../vault/vaultUtils';
import type { ShowToastFn, TranslateFn } from './vaultTypes';

interface UseVaultAuthParams {
  api: AetherAPI;
  helloStatus: VaultHelloStatus | null;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
  pendingRecoveryKey: string | null;
  setPendingRecoveryKey: (key: string | null) => void;
  clearPendingRecoveryKey: () => void;
  onLockStart?: () => void;
  setStatus: React.Dispatch<React.SetStateAction<VaultStatus | null>>;
  setHelloStatus: React.Dispatch<React.SetStateAction<VaultHelloStatus | null>>;
  lockoutSecs: number;
  setLockoutSecs: React.Dispatch<React.SetStateAction<number>>;
  lockedUntilMsRef: React.RefObject<number>;
  wasUnlockedRef: React.RefObject<boolean>;
  authTransitioningRef: React.RefObject<boolean>;
  loadVault: () => Promise<void>;
  setError: (msg: string) => void;
  setActionError: (msg: string) => void;
  showToast: ShowToastFn;
  t: TranslateFn;
}

export interface VaultAuthController {
  busy: boolean;
  helloBusy: boolean;
  pendingRecoveryKey: string | null;
  setPendingRecoveryKey: (key: string | null) => void;
  clearPendingRecoveryKey: () => void;
  handleSetup: (masterPassword: string) => Promise<boolean>;
  handleSetupMode: (payload: VaultSetupModePayload) => Promise<VaultModeActionResult>;
  handleUnlock: (masterPassword: string) => Promise<boolean>;
  handleUnlockDevice: (recoveryKey?: string) => Promise<boolean>;
  handleUnlockHello: () => Promise<boolean>;
  handleToggleHello: () => Promise<void>;
  handleLock: () => Promise<void>;
}

export function useVaultAuth({
  api,
  helloStatus,
  mountedRef,
  vaultEpochRef,
  pendingRecoveryKey,
  setPendingRecoveryKey,
  clearPendingRecoveryKey,
  onLockStart,
  setStatus,
  setHelloStatus,
  lockoutSecs,
  setLockoutSecs,
  lockedUntilMsRef,
  wasUnlockedRef,
  authTransitioningRef,
  loadVault,
  setError,
  setActionError,
  showToast,
  t,
}: UseVaultAuthParams): VaultAuthController {
  const [busy, setBusy] = useState(false);
  const [helloBusy, setHelloBusy] = useState(false);
  const authBusyRef = useRef(false);
  const helloBusyRef = useRef(false);

  // Brute-force lockout countdown (runs ONLY while locked out -> 0% idle CPU)
  useEffect(() => {
    if (lockoutSecs <= 0) return;
    const timer = window.setInterval(() => {
      if (!mountedRef.current) return;
      const remaining =
        lockedUntilMsRef.current > Date.now()
          ? Math.ceil((lockedUntilMsRef.current - Date.now()) / 1000)
          : 0;
      setLockoutSecs(remaining);
      if (remaining <= 0) {
        window.clearInterval(timer);
        void loadVault();
      }
    }, 1000);
    return () => window.clearInterval(timer);
  }, [lockoutSecs > 0, loadVault, lockedUntilMsRef, mountedRef, setLockoutSecs]);

  const applyLockoutError = useCallback(
    async (fallbackMsg: string) => {
      const st = await api.vault.getStatus().catch((err) => {
        logIgnoredError('useVaultAuth.applyLockoutError', err);
        return null;
      });
      if (!mountedRef.current) return;
      if (st) {
        setStatus(st);
        const lockedMs = normalizeTimestampMs(st.lockedUntil);
        lockedUntilMsRef.current = lockedMs;
        const remaining = lockedMs > Date.now() ? Math.ceil((lockedMs - Date.now()) / 1000) : 0;
        setLockoutSecs(remaining);
        if (remaining > 0) {
          setError(t('vault.lockedOut', { secs: remaining }));
          return;
        }
      }
      setError(fallbackMsg);
    },
    [api, lockedUntilMsRef, mountedRef, setError, setLockoutSecs, setStatus, t]
  );

  const handleSetup = useCallback(
    async (masterPassword: string): Promise<boolean> => {
      if (authBusyRef.current) return false;
      setError('');
      authBusyRef.current = true;
      setBusy(true);
      authTransitioningRef.current = true;
      try {
        const ok = await api.vault.setup(masterPassword);
        if (!mountedRef.current) return false;
        if (ok) {
          wasUnlockedRef.current = true;
          await loadVault();
          if (mountedRef.current) showToast(t('vault.createdToast'), 'success');
          return true;
        }
        setError(t('vault.createTitle'));
        return false;
      } catch (err) {
        if (mountedRef.current) {
          setError(err instanceof Error ? err.message : t('vault.createTitle'));
        }
        return false;
      } finally {
        authTransitioningRef.current = false;
        authBusyRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    },
    [api, authTransitioningRef, loadVault, mountedRef, setError, showToast, t, wasUnlockedRef]
  );

  const handleSetupMode = useCallback(
    async (payload: VaultSetupModePayload): Promise<VaultModeActionResult> => {
      if (authBusyRef.current) return { ok: false, error: t('vault.createTitle') };
      setError('');
      authBusyRef.current = true;
      setBusy(true);
      authTransitioningRef.current = true;
      try {
        const res = await api.vault.setupMode(payload);
        if (!mountedRef.current) return { ok: false, error: t('vault.createTitle') };
        if (res.ok) {
          wasUnlockedRef.current = true;
          if (res.recoveryKey) {
            setPendingRecoveryKey(res.recoveryKey);
          }
          await loadVault();
          if (mountedRef.current) showToast(t('vault.createdToast'), 'success');
          return res;
        }
        const errMsg = res.error || t('vault.createTitle');
        setError(errMsg);
        return { ...res, error: errMsg };
      } catch (err) {
        const errMsg = err instanceof Error ? err.message : t('vault.createTitle');
        if (mountedRef.current) setError(errMsg);
        return { ok: false, error: errMsg };
      } finally {
        authTransitioningRef.current = false;
        authBusyRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    },
    [api, authTransitioningRef, loadVault, mountedRef, setError, setPendingRecoveryKey, showToast, t, wasUnlockedRef]
  );

  const handleUnlock = useCallback(
    async (masterPassword: string): Promise<boolean> => {
      if (lockoutSecs > 0 || authBusyRef.current) return false;
      setError('');
      authBusyRef.current = true;
      setBusy(true);
      authTransitioningRef.current = true;
      try {
        const ok = await api.vault.unlock(masterPassword);
        if (!mountedRef.current) return false;
        if (ok) {
          wasUnlockedRef.current = true;
          await loadVault();
          if (mountedRef.current) showToast(t('vault.unlockedToast'), 'success');
          return true;
        }
        await applyLockoutError(t('vault.wrongMaster'));
        return false;
      } catch (err) {
        await applyLockoutError(err instanceof Error ? err.message : t('vault.unlockTitle'));
        return false;
      } finally {
        authTransitioningRef.current = false;
        authBusyRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    },
    [api, applyLockoutError, authTransitioningRef, loadVault, lockoutSecs, mountedRef, setError, showToast, t, wasUnlockedRef]
  );

  const handleUnlockDevice = useCallback(
    async (recoveryKey?: string): Promise<boolean> => {
      if ((recoveryKey && lockoutSecs > 0) || authBusyRef.current) return false;
      setError('');
      authBusyRef.current = true;
      setBusy(true);
      authTransitioningRef.current = true;
      try {
        const ok = await api.vault.unlockDevice(recoveryKey);
        if (!mountedRef.current) return false;
        if (ok) {
          wasUnlockedRef.current = true;
          await loadVault();
          if (mountedRef.current) showToast(t('vault.unlockedToast'), 'success');
          return true;
        }
        await applyLockoutError(
          recoveryKey ? t('vault.recoveryKeyInvalid') : t('vault.unlockTitle')
        );
        return false;
      } catch (err) {
        await applyLockoutError(
          err instanceof Error
            ? err.message
            : recoveryKey
              ? t('vault.recoveryKeyInvalid')
              : t('vault.unlockTitle')
        );
        return false;
      } finally {
        authTransitioningRef.current = false;
        authBusyRef.current = false;
        if (mountedRef.current) setBusy(false);
      }
    },
    [api, applyLockoutError, authTransitioningRef, loadVault, lockoutSecs, mountedRef, setError, showToast, t, wasUnlockedRef]
  );

  const handleUnlockHello = useCallback(async (): Promise<boolean> => {
    if (lockoutSecs > 0 || authBusyRef.current || typeof api.vault.unlockHello !== 'function') {
      return false;
    }
    setError('');
    authBusyRef.current = true;
    setBusy(true);
    authTransitioningRef.current = true;
    try {
      const ok = await api.vault.unlockHello();
      if (!mountedRef.current) return false;
      if (ok) {
        wasUnlockedRef.current = true;
        await loadVault();
        if (mountedRef.current) showToast(t('vault.unlockedToast'), 'success');
        return true;
      }
      await applyLockoutError(t('vault.helloFailedFallback'));
      return false;
    } catch (err) {
      await applyLockoutError(err instanceof Error ? err.message : t('vault.helloFailedFallback'));
      return false;
    } finally {
      authTransitioningRef.current = false;
      authBusyRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  }, [api, applyLockoutError, authTransitioningRef, loadVault, lockoutSecs, mountedRef, setError, showToast, t, wasUnlockedRef]);

  const handleToggleHello = useCallback(async () => {
    if (helloBusyRef.current || !helloStatus?.available) return;
    const epoch = vaultEpochRef.current;
    setActionError('');
    helloBusyRef.current = true;
    setHelloBusy(true);
    try {
      if (helloStatus.enabled) {
        if (typeof api.vault.helloDisable === 'function') {
          const next = await api.vault.helloDisable();
          if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
          setHelloStatus(next);
          showToast(t('vault.helloDisabledToast'), 'info');
        }
      } else if (typeof api.vault.helloEnable === 'function') {
        const next = await api.vault.helloEnable();
        if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
        setHelloStatus(next);
        if (next.enabled) {
          showToast(t('vault.helloEnabledToast'), 'success');
        }
      }
    } catch (err) {
      if (mountedRef.current && vaultEpochRef.current === epoch) {
        setActionError(err instanceof Error ? err.message : t('vault.helloFailedFallback'));
      }
    } finally {
      helloBusyRef.current = false;
      if (mountedRef.current) setHelloBusy(false);
    }
  }, [api, helloStatus, mountedRef, setActionError, setHelloStatus, showToast, t, vaultEpochRef]);

  const handleLock = useCallback(async () => {
    if (authBusyRef.current) return;
    setActionError('');
    authBusyRef.current = true;
    setBusy(true);
    vaultEpochRef.current += 1;
    wasUnlockedRef.current = false;
    onLockStart?.();
    try {
      await flushClipboardAutoClear();
      await api.vault.lock();
      if (!mountedRef.current) return;
      await loadVault();
      if (mountedRef.current) showToast(t('vault.lockedToast'), 'info');
    } catch (err) {
      if (mountedRef.current) {
        setActionError(err instanceof Error ? err.message : t('vault.lock'));
      }
    } finally {
      authBusyRef.current = false;
      if (mountedRef.current) setBusy(false);
    }
  }, [api, loadVault, mountedRef, onLockStart, setActionError, showToast, t, vaultEpochRef, wasUnlockedRef]);

  return {
    busy,
    helloBusy,
    pendingRecoveryKey,
    setPendingRecoveryKey,
    clearPendingRecoveryKey,
    handleSetup,
    handleSetupMode,
    handleUnlock,
    handleUnlockDevice,
    handleUnlockHello,
    handleToggleHello,
    handleLock,
  };
}
