import React, { useCallback, useRef, useState } from 'react';
import { Check, Copy } from 'lucide-react';
import type { AetherAPI } from '@shared/ipc';
import type { TotpCode, VaultEntrySummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { useLatestRef } from '../../../hooks/useLatestRef';
import { TotpCountdownRing } from '../../vault/TotpCountdownRing';
import { formatTotpDisplay } from '../../vault/vaultUtils';
import { pruneRecordByKeySet } from './vaultTypes';

export const VaultTotpCodeDisplay: React.FC<{
  totp: TotpCode;
  expiresAtMs?: number;
  copied: boolean;
  onCopy: (code: string) => void;
}> = React.memo(({ totp, expiresAtMs, copied, onCopy }) => {
  const { t } = useI18n();
  const period = totp.period || 30;
  return (
    <div className="rounded-ae-lg bg-tonal-surface p-3.5 flex items-center justify-between gap-3">
      <div className="flex items-center gap-3 min-w-0">
        <TotpCountdownRing
          remainingSecs={totp.remainingSecs}
          expiresAtMs={expiresAtMs}
          period={period}
          size={36}
        />
        <div className="min-w-0">
          <div className="text-caption font-medium text-tonal-teal">
            {t('vault.totpCode')}
          </div>
          <div className="font-mono text-title font-bold tracking-[0.2em] text-tonal-indigo tabular-nums mt-0.5">
            {formatTotpDisplay(totp.code)}
          </div>
        </div>
      </div>
      <button
        type="button"
        onClick={() => onCopy(totp.code)}
        className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-ae-md bg-tonal-teal-soft text-tonal-on-teal-soft hover:opacity-90 text-caption font-semibold shrink-0"
      >
        {copied ? <Check className="w-3.5 h-3.5" /> : <Copy className="w-3.5 h-3.5" />}
        {t('vault.totpCopy')}
      </button>
    </div>
  );
});
VaultTotpCodeDisplay.displayName = 'VaultTotpCodeDisplay';

export function useVaultTotp(params: {
  api: AetherAPI;
  mountedRef: React.RefObject<boolean>;
  vaultEpochRef: React.RefObject<number>;
}) {
  const { api, mountedRef, vaultEpochRef } = params;
  const [totpMap, setTotpMap] = useState<Record<string, TotpCode>>({});
  const [totpExpiresAtMap, setTotpExpiresAtMap] = useState<Record<string, number>>({});
  const totpMapRef = useLatestRef(totpMap);
  const totpExpiresAtRef = useRef<Record<string, number>>({});
  const totpReqSeqRef = useRef(0);

  const clearTotpState = useCallback(() => {
    totpReqSeqRef.current += 1;
    setTotpMap({});
    setTotpExpiresAtMap({});
    totpExpiresAtRef.current = {};
  }, []);

  const pruneTotpForEntries = useCallback((list: VaultEntrySummary[]) => {
    const activeTotpIds = new Set(list.filter((e) => e.hasTotp).map((e) => e.id));
    for (const id of Object.keys(totpExpiresAtRef.current)) {
      if (!activeTotpIds.has(id)) delete totpExpiresAtRef.current[id];
    }
    setTotpMap((prev) => pruneRecordByKeySet(prev, activeTotpIds));
    setTotpExpiresAtMap((prev) => pruneRecordByKeySet(prev, activeTotpIds));
  }, []);

  const refreshTotpCodes = useCallback(
    async (list: VaultEntrySummary[]) => {
      const withTotp = list.filter((e) => e.hasTotp);
      if (withTotp.length === 0) return;
      const epoch = vaultEpochRef.current;
      const reqSeq = ++totpReqSeqRef.current;
      const startMs = Date.now();
      for (const entry of withTotp) totpExpiresAtRef.current[entry.id] = startMs + 5000;
      const results = await Promise.all(
        withTotp.map(async (entry) => {
          try {
            return [entry.id, await api.vault.getTotp(entry.id), Date.now()] as const;
          } catch {
            return [entry.id, null, Date.now()] as const;
          }
        })
      );
      if (
        !mountedRef.current ||
        vaultEpochRef.current !== epoch ||
        totpReqSeqRef.current < reqSeq
      ) {
        return;
      }
      for (const [id, code] of results) {
        if (!code) totpExpiresAtRef.current[id] = 0;
      }
      const expiresUpdates: Record<string, number> = {};
      setTotpMap((prev) => {
        const next: Record<string, TotpCode> = { ...prev };
        for (const [id, code, fetchedAt] of results) {
          if (code) {
            next[id] = code;
            const period = code.period || 30;
            const fetchedSec = Math.floor(fetchedAt / 1000);
            const remaining =
              code.remainingSecs > 0 ? code.remainingSecs : period - (fetchedSec % period);
            const expiresAt = fetchedAt + remaining * 1000;
            totpExpiresAtRef.current[id] = expiresAt;
            expiresUpdates[id] = expiresAt;
          }
        }
        return next;
      });
      if (Object.keys(expiresUpdates).length > 0) {
        setTotpExpiresAtMap((prev) => ({ ...prev, ...expiresUpdates }));
      }
    },
    [api, mountedRef, vaultEpochRef]
  );

  return {
    totpMap,
    totpMapRef,
    totpExpiresAtMap,
    totpExpiresAtRef,
    clearTotpState,
    pruneTotpForEntries,
    refreshTotpCodes,
  };
}
