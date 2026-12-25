import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { AetherAPI } from '@shared/ipc';
import type { VaultBreachReport, VaultHealthReport } from '@shared/security-types';
import {
  NEVER_SAVE_CHANGED_EVENT,
  loadNeverSaveOrigins,
} from '../../vault/vaultUtils';
import type { TranslateFn } from './vaultTypes';

interface UseVaultHealthParams {
  api: AetherAPI;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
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
  vaultEpochRef,
  setActionError,
  tRef,
}: UseVaultHealthParams): VaultHealthController {
  const [health, setHealth] = useState<VaultHealthReport | null>(null);
  const [breachReport, setBreachReport] = useState<VaultBreachReport | null>(null);
  const [checkingBreaches, setCheckingBreaches] = useState(false);
  const [breachError, setBreachError] = useState(false);
  const [neverSaveOrigins, setNeverSaveOrigins] = useState<string[]>(() => loadNeverSaveOrigins());
  const healthSeqRef = useRef(0);
  const checkingBreachesRef = useRef(false);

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
    const epoch = vaultEpochRef.current;
    const reqSeq = ++healthSeqRef.current;
    try {
      const report = await api.vault.getHealth();
      if (
        !mountedRef.current ||
        vaultEpochRef.current !== epoch ||
        healthSeqRef.current !== reqSeq
      ) {
        return;
      }
      setHealth(report);
    } catch (err) {
      if (
        mountedRef.current &&
        vaultEpochRef.current === epoch &&
        healthSeqRef.current === reqSeq
      ) {
        setActionError(err instanceof Error ? err.message : tRef.current('vault.healthTitle'));
      }
    }
  }, [api, mountedRef, setActionError, tRef, vaultEpochRef]);

  const handleCheckBreaches = useCallback(async () => {
    if (checkingBreachesRef.current) return;
    const epoch = vaultEpochRef.current;
    checkingBreachesRef.current = true;
    setCheckingBreaches(true);
    setBreachError(false);
    try {
      const report = await api.vault.checkBreaches();
      if (!mountedRef.current || vaultEpochRef.current !== epoch) return;
      setBreachReport(report);
      if (report.error) {
        setBreachError(true);
      }
    } catch {
      if (mountedRef.current && vaultEpochRef.current === epoch) setBreachError(true);
    } finally {
      checkingBreachesRef.current = false;
      if (mountedRef.current) setCheckingBreaches(false);
    }
  }, [api, mountedRef, vaultEpochRef]);

  const invalidateBreachReport = useCallback(() => {
    setBreachReport(null);
    setBreachError(false);
  }, []);

  const resetHealthState = useCallback(() => {
    healthSeqRef.current += 1;
    checkingBreachesRef.current = false;
    setCheckingBreaches(false);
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
