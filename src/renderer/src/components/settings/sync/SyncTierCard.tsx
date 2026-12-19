import React from 'react';
import { Check, Cloud, FolderOpen, Link2, RefreshCw } from 'lucide-react';
import type { ByocProvider, SyncTier } from '@shared/types';
import { useI18n } from '../../../i18n';
import { SettingCard } from '../SettingsPrimitives';
import { BYOC_PROVIDERS } from './syncConstants';

export const SyncTierCard: React.FC<{
  compact: boolean;
  selectedTier: SyncTier;
  busyAction: string | null;
  syncing: boolean;
  pairingCode: string | null;
  pairingExpiresAt: number | null;
  joinCodeInput: string;
  byocProvider: ByocProvider;
  byocPath: string;
  onSelectTier: (tier: SyncTier) => void;
  onCreatePairing: () => void;
  onJoinCodeChange: (value: string) => void;
  onJoinPairing: (e: React.FormEvent) => void;
  onByocProviderChange: (provider: ByocProvider) => void;
  onByocPathChange: (path: string) => void;
  onPickByocFolder: () => void;
  onApplyByoc: () => void;
  onByocSyncNow: () => void;
}> = ({
  compact,
  selectedTier,
  busyAction,
  syncing,
  pairingCode,
  pairingExpiresAt,
  joinCodeInput,
  byocProvider,
  byocPath,
  onSelectTier,
  onCreatePairing,
  onJoinCodeChange,
  onJoinPairing,
  onByocProviderChange,
  onByocPathChange,
  onPickByocFolder,
  onApplyByoc,
  onByocSyncNow,
}) => {
  const { t } = useI18n();

  const tierOptions = [
    {
      id: 'tier1-spake2' as SyncTier,
      title: t('sync.tier1Spake2'),
      desc: t('sync.tier1Desc'),
    },
    {
      id: 'tier2-byoc' as SyncTier,
      title: t('sync.tier2Byoc'),
      desc: t('sync.tier2Desc'),
    },
    {
      id: 'tier3-byos' as SyncTier,
      title: t('sync.tier3Byos'),
      desc: t('sync.tier3Desc'),
    },
  ] as const;

  return (
    <SettingCard title={t('sync.tierLabel')}>
      <div
        role="group"
        aria-label={t('sync.tierLabel')}
        className={`grid gap-2.5 ${compact ? 'grid-cols-1' : 'grid-cols-1 sm:grid-cols-3'}`}
      >
        {tierOptions.map((tierOpt) => {
          const active = selectedTier === tierOpt.id;
          return (
            <button
              key={tierOpt.id}
              type="button"
              aria-pressed={active}
              onClick={() => onSelectTier(tierOpt.id)}
              className={`flex flex-col gap-1 p-3 rounded-r-lg bg-tonal-tile shadow-[var(--aether-shadow-rest)] text-left transition-colors ${
                active
                  ? 'ring-2 ring-[var(--aether-tonal-indigo)]'
                  : 'hover:bg-[var(--aether-tonal-surface)]'
              }`}
            >
              <div className="flex items-center justify-between gap-1.5">
                <span
                  className={`text-[12px] font-semibold ${
                    active ? 'text-[var(--aether-tonal-indigo)]' : 'text-chrome'
                  }`}
                >
                  {tierOpt.title}
                </span>
                {active && (
                  <Check className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
                )}
              </div>
              <p className="text-[11px] text-chrome-muted leading-snug">{tierOpt.desc}</p>
            </button>
          );
        })}
      </div>

      {selectedTier === 'tier1-spake2' && (
        <div className="pt-2.5 border-t border-[var(--aether-border)] space-y-2.5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <button
              type="button"
              disabled={busyAction !== null}
              onClick={onCreatePairing}
              className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
            >
              <Link2 className="w-3.5 h-3.5" />
              {t('sync.pairCreateBtn')}
            </button>
            {pairingCode && (
              <div
                data-testid="sync-pairing-code"
                className="inline-flex items-center gap-2 px-3 py-1 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] font-mono text-[13px] font-bold tracking-widest"
              >
                <span>{pairingCode}</span>
                {pairingExpiresAt && (
                  <span className="text-[11px] font-normal opacity-80">
                    {new Date(pairingExpiresAt).toLocaleTimeString()}
                  </span>
                )}
              </div>
            )}
          </div>

          <form onSubmit={onJoinPairing} className="flex flex-col sm:flex-row gap-2">
            <input
              type="text"
              maxLength={6}
              value={joinCodeInput}
              onChange={(e) => onJoinCodeChange(e.target.value.toUpperCase())}
              placeholder={t('sync.pairJoinPlaceholder')}
              aria-label={t('sync.pairCodeLabel')}
              className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12.5px] font-mono uppercase tracking-widest focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            <button
              type="submit"
              disabled={joinCodeInput.trim().length < 6 || busyAction !== null}
              className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-semibold text-chrome disabled:opacity-50"
            >
              <Link2 className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)]" />
              {t('sync.pairJoinBtn')}
            </button>
          </form>
        </div>
      )}

      {selectedTier === 'tier2-byoc' && (
        <div className="pt-2.5 border-t border-[var(--aether-border)] space-y-2.5">
          <div className="text-[11.5px] font-medium text-chrome-secondary">
            {t('sync.byocProviderLabel')}
          </div>
          <div className="grid grid-cols-2 sm:grid-cols-3 gap-2">
            {BYOC_PROVIDERS.map((prov) => {
              const active = byocProvider === prov.id;
              return (
                <button
                  key={prov.id}
                  type="button"
                  aria-pressed={active}
                  onClick={() => onByocProviderChange(prov.id)}
                  className={`flex items-center gap-1.5 px-3 py-2 rounded-r-lg text-[12px] font-medium transition-colors shadow-[var(--aether-shadow-rest)] ${
                    active
                      ? 'bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] font-semibold'
                      : 'bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] text-chrome'
                  }`}
                >
                  <Cloud className="w-3.5 h-3.5 shrink-0" />
                  <span className="truncate">{prov.label}</span>
                </button>
              );
            })}
          </div>
          <div className="flex flex-col sm:flex-row gap-2">
            <input
              type="text"
              value={byocPath}
              onChange={(e) => onByocPathChange(e.target.value)}
              placeholder={
                byocProvider === 's3' || byocProvider === 'webdav'
                  ? 'https://bucket.example.com/aether-sync'
                  : 'C:\\Users\\...\\OneDrive\\Apps\\Aether'
              }
              aria-label={t('sync.byocProviderLabel')}
              className="flex-1 px-3 py-1.5 rounded-r-lg bg-tonal-tile border border-transparent focus:border-accent shadow-[var(--aether-shadow-rest)] text-[12px] font-mono focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50"
            />
            {byocProvider !== 's3' && byocProvider !== 'webdav' && (
              <button
                type="button"
                disabled={busyAction !== null}
                onClick={onPickByocFolder}
                className="inline-flex items-center justify-center gap-1.5 px-3 py-1.5 rounded-r-lg bg-tonal-tile hover:bg-[var(--aether-tonal-surface)] shadow-[var(--aether-shadow-rest)] text-[12px] font-medium text-chrome disabled:opacity-50"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                {t('settings.browseFolder')}
              </button>
            )}
            <button
              type="button"
              disabled={busyAction !== null}
              onClick={onApplyByoc}
              className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-indigo)] text-[var(--aether-tonal-on-indigo)] text-[12px] font-semibold hover:opacity-95 disabled:opacity-50"
            >
              <Cloud className="w-3.5 h-3.5" />
              {t('common.save')}
            </button>
            {byocProvider !== 's3' && byocProvider !== 'webdav' && (
              <button
                type="button"
                disabled={busyAction !== null || syncing}
                onClick={onByocSyncNow}
                className="inline-flex items-center justify-center gap-1.5 px-3.5 py-1.5 rounded-r-lg bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] text-[12px] font-semibold hover:opacity-90 disabled:opacity-50"
              >
                <RefreshCw
                  className={`w-3.5 h-3.5 ${busyAction === 'byoc-sync' ? 'animate-spin' : ''}`}
                />
                {t('sync.syncNowBtn')}
              </button>
            )}
          </div>
        </div>
      )}
    </SettingCard>
  );
};
