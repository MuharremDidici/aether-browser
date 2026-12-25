import React from 'react';
import { RefreshCw } from 'lucide-react';
import type { TunnelConfig } from '@shared/security-types';
import { TunnelPopoverTorAdvanced } from '../TunnelPopoverTorAdvanced';
import type { TunnelTranslateFn } from './types';

interface TunnelTorSectionProps {
  torPercent: number;
  sanitizedTorStatusText: string;
  torCircuitGen: number;
  isError: boolean;
  rotatingCircuit: boolean;
  onNewCircuit: () => void;
  torAdvancedOpen: boolean;
  onToggleTorAdvanced: () => void;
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
  t: TunnelTranslateFn;
}

export const TunnelTorSection: React.FC<TunnelTorSectionProps> = ({
  torPercent,
  sanitizedTorStatusText,
  torCircuitGen,
  isError,
  rotatingCircuit,
  onNewCircuit,
  torAdvancedOpen,
  onToggleTorAdvanced,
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
  <div className="p-3 rounded-ae-lg bg-tonal-tile shadow-ae-rest space-y-2.5">
    <div className="flex items-center justify-between gap-2 text-micro">
      <div className="flex items-center gap-1.5 min-w-0">
        <span className="font-semibold text-[var(--aether-tonal-indigo)] truncate">
          {t('tunnel.torProgressLabel')}
        </span>
        <span className="aether-badge bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)] shrink-0">
          {t('tunnel.torEngineLabel')}
        </span>
      </div>
      <span className="font-mono font-bold tabular-nums text-[var(--aether-tonal-teal)] shrink-0">
        {torPercent}%
      </span>
    </div>

    <div
      role="progressbar"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={torPercent}
      aria-label={t('tunnel.torProgressLabel')}
      className="w-full h-1.5 rounded-full bg-[var(--aether-tonal-surface-high)] overflow-hidden"
    >
      <div
        className="h-full w-full rounded-full bg-[var(--aether-tonal-indigo)] origin-left rtl:origin-right transition-transform duration-ae-state"
        style={{ transform: `scaleX(${Math.max(0, Math.min(1, torPercent / 100))})` }}
      />
    </div>

    {(sanitizedTorStatusText || torCircuitGen > 0) && (
      <div className="flex items-center justify-between gap-2 text-micro text-chrome-muted">
        <span className="truncate">{sanitizedTorStatusText}</span>
        {torCircuitGen > 0 && (
          <span className="font-mono shrink-0 tabular-nums text-chrome-secondary">
            {t('tunnel.circuitGen', { gen: torCircuitGen })}
          </span>
        )}
      </div>
    )}

    <button
      type="button"
      disabled={rotatingCircuit}
      onClick={onNewCircuit}
      className="aether-btn-primary w-full py-1.5 px-2.5 rounded-ae-md text-caption"
    >
      <RefreshCw className={`w-3.5 h-3.5 ${rotatingCircuit ? 'animate-spin' : ''}`} />
      {isError ? t('tunnel.torRetry') : t('tunnel.newTorCircuit')}
    </button>

    <TunnelPopoverTorAdvanced
      torAdvancedOpen={torAdvancedOpen}
      onToggleOpen={onToggleTorAdvanced}
      tunnelConfig={tunnelConfig}
      torEphemeralFallback={torEphemeralFallback}
      onionSupported={onionSupported}
      regionNames={regionNames}
      bridgesDraft={bridgesDraft}
      savingBridges={savingBridges}
      onBridgesDraftChange={onBridgesDraftChange}
      onSaveBridges={onSaveBridges}
      onChangeExitCountry={onChangeExitCountry}
      onToggleEphemeralPrivate={onToggleEphemeralPrivate}
      t={t}
    />
  </div>
);
