import React, { useEffect, useState } from 'react';
import { Copy, Fingerprint, KeyRound, Loader2, Terminal } from 'lucide-react';
import type { VaultPasskeySummary, VaultSshKeySummary } from '@shared/types';
import { useI18n } from '../../../i18n';
import { useApi } from '../../../store/useBrowserStore';
import { formatRelativeDays } from '../../vault/vaultUtils';

export interface VaultPasskeysTabProps {
  compact: boolean;
  onCopySecret: (text: string, label: string) => Promise<boolean>;
  onCountsLoaded?: (passkeysCount: number, sshCount: number) => void;
}

export const VaultPasskeysTab: React.FC<VaultPasskeysTabProps> = ({
  compact,
  onCopySecret,
  onCountsLoaded,
}) => {
  const api = useApi();
  const { t } = useI18n();
  const [passkeys, setPasskeys] = useState<VaultPasskeySummary[]>([]);
  const [sshKeys, setSshKeys] = useState<VaultSshKeySummary[]>([]);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let active = true;
    const load = async () => {
      setLoading(true);
      try {
        const [pkList, sshList] = await Promise.all([
          typeof api.vault.passkeysList === 'function'
            ? api.vault.passkeysList().catch(() => [] as VaultPasskeySummary[])
            : Promise.resolve([] as VaultPasskeySummary[]),
          typeof api.vault.sshList === 'function'
            ? api.vault.sshList().catch(() => [] as VaultSshKeySummary[])
            : Promise.resolve([] as VaultSshKeySummary[]),
        ]);
        if (!active) return;
        const safePk = Array.isArray(pkList) ? pkList : [];
        const safeSsh = Array.isArray(sshList) ? sshList : [];
        setPasskeys(safePk);
        setSshKeys(safeSsh);
        onCountsLoaded?.(safePk.length, safeSsh.length);
      } finally {
        if (active) setLoading(false);
      }
    };
    void load();
    return () => {
      active = false;
    };
  }, [api, onCountsLoaded]);

  if (loading) {
    return (
      <div className="flex-1 flex items-center justify-center text-chrome-muted text-[13px] gap-2">
        <Loader2 className="w-4 h-4 animate-spin text-[var(--aether-tonal-teal)]" />
        <span>{t('vault.loading')}</span>
      </div>
    );
  }

  return (
    <div className="flex-1 overflow-y-auto space-y-5 min-h-0">
      {/* Passkeys Section */}
      <section className="space-y-3">
        <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
          <Fingerprint className="w-4 h-4 text-[var(--aether-tonal-teal)]" />
          <span>{t('vault.passkeysTitle')}</span>
          <span className="font-mono text-[11.5px] text-chrome-muted tabular-nums">
            ({passkeys.length})
          </span>
        </h2>

        {passkeys.length === 0 ? (
          <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-10 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-r-xl bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] flex items-center justify-center">
              <Fingerprint className="w-5 h-5" />
            </div>
            <div className="text-[13px] font-medium text-chrome-secondary">
              {t('vault.passkeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {passkeys.map((pk) => (
              <div
                key={pk.id}
                className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-semibold text-chrome truncate">
                      {pk.rpId}
                    </div>
                    <div className="text-[11.5px] text-chrome-muted truncate">{pk.userName}</div>
                  </div>
                  <span className="px-2 py-0.5 rounded-[6px] bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[11px] font-mono font-semibold shrink-0">
                    {pk.algorithm}
                  </span>
                </div>
                <div className="flex items-center justify-between gap-2 pt-2 border-t border-[var(--aether-border)] text-[11px] text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(pk.createdAt, t)}
                  </span>
                  <button
                    type="button"
                    onClick={() => void onCopySecret(pk.credentialId, pk.rpId)}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                  >
                    <Copy className="w-3 h-3" />
                    <span>{t('common.copy')}</span>
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* SSH Keys Section */}
      <section className="space-y-3">
        <h2 className="text-[14px] font-semibold text-chrome flex items-center gap-2">
          <Terminal className="w-4 h-4 text-[var(--aether-tonal-indigo)]" />
          <span>{t('vault.sshKeysTitle')}</span>
          <span className="font-mono text-[11.5px] text-chrome-muted tabular-nums">
            ({sshKeys.length})
          </span>
        </h2>

        {sshKeys.length === 0 ? (
          <div className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] py-10 px-6 text-center space-y-2">
            <div className="w-10 h-10 mx-auto rounded-r-xl bg-[var(--aether-tonal-surface)] text-chrome-secondary flex items-center justify-center">
              <KeyRound className="w-5 h-5" />
            </div>
            <div className="text-[13px] font-medium text-chrome-secondary">
              {t('vault.sshKeysEmpty')}
            </div>
          </div>
        ) : (
          <div className={`grid gap-3 ${compact ? 'grid-cols-1' : 'grid-cols-1 md:grid-cols-2'}`}>
            {sshKeys.map((key) => (
              <div
                key={key.id}
                className="rounded-r-2xl bg-[var(--aether-tonal-surface-low)] p-4 space-y-2.5"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="text-[13.5px] font-semibold text-chrome truncate">
                      {key.label}
                    </div>
                    {key.comment && (
                      <div className="text-[11.5px] text-chrome-muted truncate">{key.comment}</div>
                    )}
                  </div>
                  <span className="px-2 py-0.5 rounded-[6px] bg-tonal-tile text-chrome-secondary text-[11px] font-mono font-semibold shrink-0">
                    {key.algorithm}
                  </span>
                </div>
                <div className="rounded-r-lg bg-tonal-tile px-3 py-2 font-mono text-[11px] text-chrome-secondary break-all select-text">
                  {key.fingerprintSha256}
                </div>
                <div className="flex items-center justify-between gap-2 text-[11px] text-chrome-muted">
                  <span className="tabular-nums">
                    {t('vault.metaCreated')}: {formatRelativeDays(key.createdAt, t)}
                  </span>
                  <button
                    type="button"
                    onClick={() => void onCopySecret(key.publicKeyOpenssh, key.label)}
                    className="inline-flex items-center gap-1 px-2 py-1 rounded-r-md bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome text-[11px] font-medium"
                  >
                    <Copy className="w-3 h-3" />
                    <span>{t('common.copy')}</span>
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
};
