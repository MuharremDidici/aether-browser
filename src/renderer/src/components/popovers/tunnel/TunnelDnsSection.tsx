import React from 'react';
import type { FormEvent } from 'react';
import { Check, Globe } from 'lucide-react';
import { DOH_PROVIDERS } from './types';
import type { TunnelTranslateFn } from './types';

interface TunnelDnsSectionProps {
  currentDohProvider: string;
  isDohTunnelActive: boolean;
  dohLastLatencyMs?: number | null;
  customDohDraft: string;
  savingCustomDoh: boolean;
  customDohError: string;
  onProviderChange: (provider: string) => void;
  onCustomDohDraftChange: (value: string) => void;
  onSaveCustomDoh: (e: FormEvent) => void;
  t: TunnelTranslateFn;
}

export const TunnelDnsSection: React.FC<TunnelDnsSectionProps> = ({
  currentDohProvider,
  isDohTunnelActive,
  dohLastLatencyMs,
  customDohDraft,
  savingCustomDoh,
  customDohError,
  onProviderChange,
  onCustomDohDraftChange,
  onSaveCustomDoh,
  t,
}) => {
  const isCustomDoh = currentDohProvider === 'custom';

  return (
    <div className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2">
      <div className="flex items-center justify-between gap-2">
        <label
          htmlFor="tunnel-doh-provider"
          className="text-caption font-semibold text-chrome flex items-center gap-1.5 min-w-0"
        >
          <Globe className="w-3.5 h-3.5 text-[var(--aether-tonal-teal)] shrink-0" />
          <span className="truncate">{t('tunnel.dohQuickLabel')}</span>
        </label>
        <div className="flex items-center gap-1.5 shrink-0">
          {typeof dohLastLatencyMs === 'number' && dohLastLatencyMs > 0 && (
            <span className="text-micro font-mono text-[var(--aether-tonal-teal)] tabular-nums">
              {dohLastLatencyMs} ms
            </span>
          )}
          <span
            className={`aether-badge shrink-0 ${
              isDohTunnelActive
                ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                : 'bg-[var(--aether-tonal-surface-high)] text-chrome-muted'
            }`}
          >
            {isDohTunnelActive ? t('tunnel.dohActiveBadge') : t('tunnel.dohInactiveBadge')}
          </span>
        </div>
      </div>

      <select
        id="tunnel-doh-provider"
        aria-label={t('tunnel.dohQuickLabel')}
        value={currentDohProvider}
        onChange={(e) => onProviderChange(e.target.value)}
        className="aether-input w-full px-2.5 py-1.5 text-caption"
      >
        {DOH_PROVIDERS.map((p) => (
          <option key={p.id} value={p.id}>
            {t(p.labelKey)}
          </option>
        ))}
      </select>

      {isCustomDoh && (
        <form onSubmit={onSaveCustomDoh} className="space-y-1.5">
          <div className="flex items-center gap-1.5">
            <input
              type="url"
              value={customDohDraft}
              onChange={(e) => onCustomDohDraftChange(e.target.value)}
              placeholder={t('doh.customUrlPlaceholder')}
              aria-label={t('tunnel.customDohLabel')}
              className="aether-input flex-1 min-w-0 px-2.5 py-1.5 text-micro font-mono"
            />
            <button
              type="submit"
              disabled={savingCustomDoh || !customDohDraft.trim()}
              className="aether-btn-primary px-2.5 py-1.5 rounded-ae-md text-micro shrink-0"
            >
              <Check className="w-3 h-3" />
              {t('tunnel.saveCustomDoh')}
            </button>
          </div>
          {customDohError && (
            <p className="text-micro text-[var(--aether-danger-fg)] leading-snug">
              {customDohError}
            </p>
          )}
        </form>
      )}
    </div>
  );
};
