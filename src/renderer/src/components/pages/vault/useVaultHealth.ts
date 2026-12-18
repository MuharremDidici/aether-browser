import { useCallback, useEffect, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultBreachReport, VaultHealthReport } from '@shared/security-types';
import {
  NEVER_SAVE_CHANGED_EVENT,
  loadNeverSaveOrigins,
} from '../../vault/vaultUtils';
import type { TranslateFn } from './vaultTypes';

export interface UseVaultHealthParams {
  api: AetherAPI;
  mountedRef: React.RefObject<boolean>;
  setActionError: (msg: string) => void;
  tRef: React.RefObject<TranslateFn>;
}

export interface VaultHealthController {
  health: VaultHealthReport | null;
  setHealth: React.Dispatch<React.SetStateAction<VaultHealthReport | null>>;
  breachReport: VaultBreachReport | null;
  checkingBreaches: boolean;
  breachError: boolean;
  neverSaveOrigins: string[];
  loadHealth: () => Promise<void>;
  handleCheckBreaches: () => Promise<void>;
  invalidateBreachReport: () => void;
  resetHealthState: () => void;
}

export function useVaultHealth({
  api,
  mountedRef,
  setActionError,
  tRef,
}: UseVaultHealthParams): VaultHealthController {
  const [health, setHealth] = useState<VaultHealthReport | null>(null);
  const [breachReport, setBreachReport] = useState<VaultBreachReport | null>(null);
  const [checkingBreaches, setCheckingBreaches] = useState(false);
  const [breachError, setBreachError] = useState(false);
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());

  useEffect(() => {
    const syncNeverSave = () => setNeverSaveOrigins(loadNeverSaveOrigins());
    window.addEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
    window.addEventListener('storage', syncNeverSave);
    return () => {
      window.removeEventListener(NEVER_SAVE_CHANGED_EVENT, syncNeverSave);
      window.removeEventListener('storage', syncNeverSave);
    };
  }, []);

  const loadHealth = useCallback(async () => {
    try {
      const report = await api.vault.getHealth();
      setHealth(report);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : tRef.current('vault.healthTitle'));
    }
  }, [api, setActionError, tRef]);

  const handleCheckBreaches = useCallback(async () => {
    if (checkingBreaches) return;
    setCheckingBreaches(true);
    setBreachError(false);
    try {
      const report = await api.vault.checkBreaches();
      if (!mountedRef.current) return;
      setBreachReport(report);
      if (report.error) {
        setBreachError(true);
      }
    } catch {
      if (mountedRef.current) setBreachError(true);
    } finally {
      if (mountedRef.current) setCheckingBreaches(false);
    }
  }, [api, checkingBreaches, mountedRef]);

  const invalidateBreachReport = useCallback(() => {
    setBreachReport(null);
    setBreachError(false);
  }, []);

  const resetHealthState = useCallback(() => {
    setHealth(null);
    setBreachReport(null);
    setBreachError(false);
  }, []);

  return {
    health,
    setHealth,
    breachReport,
    checkingBreaches,
    breachError,
    neverSaveOrigins,
    loadHealth,
    handleCheckBreaches,
    invalidateBreachReport,
    resetHealthState,
  };
}
