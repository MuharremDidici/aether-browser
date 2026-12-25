import React from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
} from 'lucide-react';
import { TOR_EXIT_COUNTRIES } from '@shared/constants';
import type { TunnelConfig } from '@shared/security-types';
import { tl } from '../../i18n';
import { ToggleSwitch } from '../ToggleSwitch';

interface TunnelPopoverTorAdvancedProps {
  torAdvancedOpen: boolean;
  onToggleOpen: () => void;
  tunnelConfig: TunnelConfig & { torBridges?: string[]; torEphemeralPrivate?: boolean };
  torEphemeralFallback?: boolean;
  onionSupported?: boolean;
  regionNames: Intl.DisplayNames | null;
  bridgesDraft: string;
  savingBridges: boolean;
  onBridgesDraftChange: (value: string) => void;
  onSaveBridges: () => void;
  onChangeExitCountry: (country: string) => void;
  onToggleEphemeralPrivate: (enabled: boolean) => void;
  t: (key: string, vars?: Record<string, string | number>) => string;
}

export const TunnelPopoverTorAdvanced: React.FC<TunnelPopoverTorAdvancedProps> = ({
  torAdvancedOpen,
  onToggleOpen,
  tunnelConfig,
  torEphemeralFallback,
  onionSupported,
  regionNames,
  bridgesDraft,
  savingBridges,
  onBridgesDraftChange,
  onSaveBridges,
  onChangeExitCountry,
  onToggleEphemeralPrivate,
  t,
}) => (
  <div className="pt-1 border-t border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)]">
    <button
      type="button"
      aria-expanded={torAdvancedOpen}
      onClick={onToggleOpen}
      className="w-full flex items-center justify-between py-1.5 text-caption font-semibold text-chrome-secondary hover:text-chrome transition-colors"
    >
      <span>{tl(t, 'tunnel.advancedTor', 'Advanced Tor Settings')}</span>
      {torAdvancedOpen ? (
        <ChevronDown className="w-3.5 h-3.5 text-chrome-muted" />
      ) : (
        <ChevronRight className="w-3.5 h-3.5 text-chrome-muted rtl:rotate-180" />
      )}
    </button>

    {torAdvancedOpen && (
      <div className="pt-2 space-y-3">
        <div className="space-y-1.5">
          <label
            htmlFor="tunnel-tor-exit-country"
            className="block text-micro font-semibold text-chrome"
          >
            {t('tunnel.exitCountry')}
          </label>
          <select
            id="tunnel-tor-exit-country"
            aria-label={t('tunnel.exitCountry')}
            value={tunnelConfig.torExitCountry || ''}
            onChange={(e) => onChangeExitCountry(e.target.value)}
            className="aether-input w-full px-2.5 py-1.5 text-caption"
          >
            <option value="">{t('tunnel.exitCountryAuto')}</option>
            {TOR_EXIT_COUNTRIES.map((c) => {
              const code = c.code.toUpperCase();
              let localized: string | undefined;
              try {
                localized = regionNames?.of(code);
              } catch {
                localized = undefined;
              }
              const displayLabel = localized ? `${localized} (${code})` : c.label;
              return (
                <option key={c.code} value={c.code}>
                  {displayLabel}
                </option>
              );
            })}
          </select>
          <p className="text-micro text-chrome-muted leading-snug">
            {t('tunnel.exitCountryHint')}
          </p>
          <p className="text-micro text-[var(--aether-warning-fg)] leading-snug">
            {t('tunnel.torCloudflareHint')}
          </p>
        </div>

        <div className="pt-2 border-t border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)] flex items-center justify-between gap-3">
          <div className="min-w-0">
            <div className="text-micro font-semibold text-chrome">
              {t('tunnel.torEphemeralPrivate')}
            </div>
            <p className="text-micro text-chrome-muted leading-snug">
              {tl(
                t,
                'tunnel.torEphemeralPrivateDesc',
                'Keep Tor tabs in isolated in-memory private sessions so regular site logins stay protected and are restored on exit'
              )}
            </p>
          </div>
          <ToggleSwitch
            size="sm"
            ariaLabel={t('tunnel.torEphemeralPrivate')}
            checked={Boolean(tunnelConfig.torEphemeralPrivate ?? torEphemeralFallback ?? true)}
            onChange={onToggleEphemeralPrivate}
          />
        </div>

        <div className="pt-2 border-t border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)] space-y-1.5">
          <div className="flex items-center justify-between gap-2">
            <label
              htmlFor="tunnel-tor-bridges"
              className="text-micro font-semibold text-chrome"
            >
              {t('tunnel.torBridgesLabel')}
            </label>
            <button
              type="button"
              disabled={savingBridges}
              onClick={onSaveBridges}
              className="aether-btn-primary px-2.5 py-1 rounded-ae-md text-micro shrink-0"
            >
              <Check className="w-3 h-3" />
              {t('common.save')}
            </button>
          </div>
          <textarea
            id="tunnel-tor-bridges"
            aria-label={t('tunnel.torBridgesLabel')}
            rows={2}
            value={bridgesDraft}
            onChange={(e) => onBridgesDraftChange(e.target.value)}
            placeholder={t('tunnel.torBridgesPlaceholder')}
            className="aether-input w-full px-2.5 py-1.5 text-micro font-mono resize-y"
          />
          <p className="text-micro text-chrome-muted leading-snug">
            {t('tunnel.torBridgesHint')}
          </p>
        </div>

        <div className="space-y-1.5 pt-2 border-t border-[color-mix(in_srgb,var(--aether-border)_70%,transparent)] text-micro text-chrome-muted leading-snug">
          <p>{t('tunnel.torNotice')}</p>
          {onionSupported ? (
            <p className="text-[var(--aether-tonal-teal)] flex items-center gap-1 font-medium">
              <CheckCircle2 className="w-3 h-3 shrink-0" />
              <span>{t('tunnel.onionSupportedBadge')}</span>
            </p>
          ) : (
            <p className="text-[var(--aether-warning-fg)] flex items-center gap-1">
              <AlertTriangle className="w-3 h-3 shrink-0" />
              <span>{t('tunnel.torOnionUnsupported')}</span>
            </p>
          )}
        </div>
      </div>
    )}
  </div>
);
